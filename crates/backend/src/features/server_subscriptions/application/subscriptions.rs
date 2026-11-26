//! Создание, отмена и публикация изменений подписок сервера.

mod currency_codes;

use cheenhub_contracts::ServerTierResponse;
use cheenhub_contracts::rest::CreateServerSubscriptionRequest;
use uuid::Uuid;

use super::{QualityPublicationSlot, tier::tier_for_count};
use crate::features::auth::application::require_current_user;
use crate::features::auth::error::AuthError;
use crate::features::server_subscriptions::error::SubscriptionError;
use crate::features::server_subscriptions::infrastructure::SubscriptionChange;
use crate::features::server_subscriptions::realtime;
use crate::features::servers::application::user_has_server_access;
use crate::features::servers::domain::Server;
use crate::state::AppState;

/// Максимальная допустимая сумма подписки в минимальных единицах валюты.
const MAX_SUBSCRIPTION_AMOUNT_CENTS: i64 = 10_000_000_000;

enum OwnChange {
    Create(CreateServerSubscriptionRequest),
    Cancel,
}

/// Создаёт активную подписку сервера для текущего пользователя.
///
/// Доступ к серверу проверяется до валидации суммы и валюты. Возвращает уровень
/// после создания или конфликт, когда у пользователя уже есть активная подписка.
pub(crate) async fn create_own_subscription(
    state: &AppState,
    token: &str,
    server_id: String,
    request: CreateServerSubscriptionRequest,
) -> Result<ServerTierResponse, SubscriptionError> {
    change_own_subscription(state, token, server_id, OwnChange::Create(request)).await
}

/// Отменяет активную подписку текущего пользователя и возвращает новый уровень.
///
/// Отсутствие доступа или активной подписки приводит к `NotFound`.
pub(crate) async fn cancel_own_subscription(
    state: &AppState,
    token: &str,
    server_id: String,
) -> Result<ServerTierResponse, SubscriptionError> {
    change_own_subscription(state, token, server_id, OwnChange::Cancel).await
}

async fn change_own_subscription(
    state: &AppState,
    token: &str,
    server_id: String,
    change: OwnChange,
) -> Result<ServerTierResponse, SubscriptionError> {
    let (user, _) = require_current_user(state, token)
        .await
        .map_err(map_auth_error)?;
    let server_id = Uuid::parse_str(&server_id)
        .map_err(|_| SubscriptionError::BadRequest("Сервер не найден.".to_owned()))?;
    if !user_has_server_access(state, &user.id, &server_id).await? {
        tracing::debug!(%server_id, user_id = %user.id, "rejected subscription change before queue admission");
        return Err(SubscriptionError::NotFound("Сервер не найден.".to_owned()));
    }
    let state = state.clone();
    let token = token.to_owned();
    let user_id = user.id;

    let slot = state
        .server_quality_changes
        .try_reserve_user(server_id, user_id)?;

    // После записи уведомление должно завершиться и при закрытии HTTP-запроса.
    tokio::spawn(async move {
        let _quality = state.server_quality_changes.lock(server_id).await;
        let account = state.auth_store.lock_account_lifecycle(&user_id).await?;
        require_current_user(&state, &token)
            .await
            .map_err(map_auth_error)?;

        if !user_has_server_access(&state, &user_id, &server_id).await? {
            return Err(SubscriptionError::NotFound("Сервер не найден.".to_owned()));
        }
        let server = state
            .server_store
            .find_server(&server_id)
            .await?
            .ok_or_else(|| SubscriptionError::NotFound("Сервер не найден.".to_owned()))?;

        let (result, previous_count) = match change {
            OwnChange::Create(request) => {
                let currency = validated_subscription_request(&request)?;
                let result = state
                    .subscription_store
                    .create_active(server_id, user_id, request.amount_cents, currency)
                    .await
                    .map_err(map_create_error)?;
                let previous_count = result.active_count.saturating_sub(1);
                (result, previous_count)
            }
            OwnChange::Cancel => {
                let result = state
                    .subscription_store
                    .cancel_active(&server_id, &user_id)
                    .await?
                    .ok_or_else(|| {
                        SubscriptionError::NotFound("Активная подписка не найдена.".to_owned())
                    })?;
                let previous_count = result.active_count.saturating_add(1);
                (result, previous_count)
            }
        };
        drop(account);
        let (tier, publication) =
            publish_change(&state, &server, result, previous_count, slot).await;
        drop(_quality);
        if let Err(error) = publication.await {
            tracing::error!(%server_id, %error, "quality publication task failed");
        }
        Ok(tier)
    })
    .await
    .map_err(anyhow::Error::from)?
}

/// Отменяет подписки аккаунта по окончании срока восстановления.
///
/// Повторный вызов безопасен: уже отменённые и каскадно удалённые подписки
/// пропускаются. Каждая отмена обновляет уровень соответствующего сервера.
pub(crate) async fn cancel_for_deleted_account(
    state: &AppState,
    user_id: &Uuid,
) -> anyhow::Result<()> {
    for server_id in state.subscription_store.active_server_ids(user_id).await? {
        let slot = state.server_quality_changes.try_reserve_system(server_id)?;
        let _quality = state.server_quality_changes.lock(server_id).await;
        let Some(server) = state.server_store.find_server(&server_id).await? else {
            continue;
        };
        if let Some(result) = state
            .subscription_store
            .cancel_active(&server_id, user_id)
            .await?
        {
            let previous_count = result.active_count.saturating_add(1);
            let (_, publication) =
                publish_change(state, &server, result, previous_count, slot).await;
            drop(_quality);
            // Финализация аккаунта не ждёт сетевого I/O; публикация уже стоит в FIFO.
            tokio::spawn(async move {
                if let Err(error) = publication.await {
                    tracing::error!(%server_id, %error, "account cleanup quality publication task failed");
                }
            });
        }
    }
    Ok(())
}

async fn publish_change(
    state: &AppState,
    server: &Server,
    change: SubscriptionChange,
    previous_count: u32,
    slot: QualityPublicationSlot,
) -> (ServerTierResponse, tokio::task::JoinHandle<()>) {
    let before = tier_for_count(previous_count);
    let after = tier_for_count(change.active_count);
    let before_audio = server
        .audio_bitrate_bps
        .min(before.limits.audio_bitrate_max_bps);
    let after_audio = server
        .audio_bitrate_bps
        .min(after.limits.audio_bitrate_max_bps);
    let quality_changed = before_audio != after_audio || before.limits != after.limits;
    let revision = state.server_quality_changes.next_revision();
    if quality_changed {
        let updated = state
            .voice_presence_store
            .update_server_limits(&server.id, after.limits, after_audio)
            .await;
        tracing::debug!(server_id = %server.id, updated, revision, "updated active voice quality limits");
    }
    let publication_state = state.clone();
    let server_id = server.id;
    let published_tier = after.clone();
    let stored_audio_bitrate_bps = server.audio_bitrate_bps;
    let publication = state.server_quality_changes.enqueue(slot, async move {
        if quality_changed {
            crate::features::voice_chat::application::broadcast_server_audio_bitrate(
                &publication_state,
                &server_id,
                after_audio,
                Some(published_tier.limits),
                revision,
            )
            .await;
        }
        realtime::broadcast_server_tier_changed(
            &publication_state,
            &server_id,
            &published_tier,
            stored_audio_bitrate_bps,
            revision,
        )
        .await;
    });
    tracing::info!(
        server_id = %server.id,
        user_id = %change.subscription.user_id,
        subscription_id = %change.subscription.id,
        status = change.subscription.status.as_str(),
        before_level = before.level,
        after_level = after.level,
        active_subscription_count = after.active_subscription_count,
        "changed server subscription"
    );
    (after, publication)
}

/// Валидирует сумму и валюту и возвращает нормализованный код валюты.
fn validated_subscription_request(
    request: &CreateServerSubscriptionRequest,
) -> Result<String, SubscriptionError> {
    if request.amount_cents <= 0 || request.amount_cents >= MAX_SUBSCRIPTION_AMOUNT_CENTS {
        return Err(SubscriptionError::BadRequest(format!(
            "Сумма должна быть больше 0 и меньше {MAX_SUBSCRIPTION_AMOUNT_CENTS}."
        )));
    }

    let currency = request.currency.as_deref().unwrap_or("RUB");
    if !currency_codes::is_iso_4217(currency) {
        return Err(SubscriptionError::BadRequest(
            "Неизвестный код валюты ISO 4217.".to_owned(),
        ));
    }

    Ok(currency.to_owned())
}

/// Маппит ошибку создания подписки: дубликат → конфликт, прочее → внутренняя ошибка.
fn map_create_error(error: anyhow::Error) -> SubscriptionError {
    if error.is::<crate::features::server_subscriptions::infrastructure::ActiveSubscriptionExists>()
    {
        return SubscriptionError::Conflict(
            "У тебя уже есть активная подписка на этом сервере.".to_owned(),
        );
    }

    SubscriptionError::Internal(error)
}

/// Маппит ошибку аутентификации в ошибку подписок сервера.
fn map_auth_error(error: AuthError) -> SubscriptionError {
    match error {
        AuthError::BadRequest(message) | AuthError::Unauthorized(message) => {
            SubscriptionError::Unauthorized(message)
        }
        AuthError::RefreshRejected { message, .. }
        | AuthError::RefreshRotationInProgress(message) => SubscriptionError::Unauthorized(message),
        AuthError::Conflict(message) | AuthError::RateLimited(message) => {
            SubscriptionError::BadRequest(message)
        }
        AuthError::Misconfigured { message, .. } => {
            SubscriptionError::Internal(anyhow::anyhow!(message))
        }
        AuthError::Internal(error) => SubscriptionError::Internal(error),
    }
}
