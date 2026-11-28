//! Загрузка и изменение конфигурации аутентифицированного пользователя.

use crate::features::auth::{application as auth, error::AuthError};
use crate::state::AppState;
use cheenhub_contracts::server_layout::{
    LayoutOperationRequest, LayoutOperationStatus, LayoutSnapshot,
};
use uuid::Uuid;

pub(super) async fn process(
    state: &AppState,
    token: &str,
    request: Option<&LayoutOperationRequest>,
) -> Result<(LayoutSnapshot, Option<LayoutOperationStatus>), AuthError> {
    let user = auth::me(state, token).await?;
    let user_id = Uuid::parse_str(&user.id)
        .map_err(|_| AuthError::Unauthorized("Сессия истекла. Войди снова.".to_owned()))?;
    let permit = state.layout_admission.try_reserve(user_id).map_err(|_| {
        AuthError::RateLimited("Слишком много операций. Повтори попытку немного позже.".to_owned())
    })?;
    if request.is_some() {
        state
            .layout_admission
            .try_delivery(user_id)
            .map_err(map_layout_error)?;
    }
    let state = state.clone();
    let token = token.to_owned();
    let request = request.cloned();
    // Запись и публикация переживают отмену HTTP-запроса, но подтверждение записи
    // не зависит от скорости realtime-получателей. Permit ограничивает и публикацию.
    let (reply, result) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _permit = permit;
        match process_snapshot(&state, &token, user_id, request.as_ref()).await {
            Ok((snapshot, status, changed)) => {
                let publication = async {
                    if changed || status == Some(LayoutOperationStatus::AlreadyApplied) {
                        tracing::debug!(%user_id, revision = snapshot.layout.revision, "publishing committed server layout after REST acknowledgement");
                        super::realtime::publish(&state, user_id, &snapshot).await;
                    }
                };
                acknowledge_then_publish(reply, snapshot.clone(), status, publication).await;
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    });
    result
        .await
        .map_err(|error| AuthError::Internal(error.into()))?
}

// Передача подтверждения не должна ждать сетевой записи, даже при занятом потоке.
async fn acknowledge_then_publish(
    reply: tokio::sync::oneshot::Sender<
        Result<(LayoutSnapshot, Option<LayoutOperationStatus>), AuthError>,
    >,
    snapshot: LayoutSnapshot,
    status: Option<LayoutOperationStatus>,
    publication: impl std::future::Future<Output = ()>,
) {
    let _ = reply.send(Ok((snapshot, status)));
    publication.await;
}

fn map_layout_error(error: anyhow::Error) -> AuthError {
    if error.is::<super::admission::MutationRateExceeded>() {
        AuthError::RateLimited(
            "Слишком частые изменения порядка серверов. Повтори попытку немного позже.".to_owned(),
        )
    } else {
        AuthError::Internal(error)
    }
}

async fn process_snapshot(
    state: &AppState,
    token: &str,
    user_id: Uuid,
    request: Option<&LayoutOperationRequest>,
) -> Result<(LayoutSnapshot, Option<LayoutOperationStatus>, bool), AuthError> {
    let _guard = state
        .auth_store
        .lock_account_lifecycle(&user_id)
        .await
        .map_err(AuthError::Internal)?;
    auth::me(state, token).await?;
    let servers = state
        .server_store
        .list_servers(&user_id)
        .await
        .map_err(AuthError::Internal)?;
    let server_ids = servers
        .iter()
        .map(|access| access.server.id)
        .collect::<Vec<_>>();
    let (snapshot, status, changed) = state
        .layout_store
        .process(user_id, &server_ids, request, &state.layout_admission)
        .await
        .map_err(map_layout_error)?;
    if let Some(request) = request {
        tracing::debug!(%user_id, operation_id = %request.operation_id, revision = snapshot.layout.revision, ?status, "processed server layout operation");
    }
    Ok((snapshot, status, changed))
}

/// Согласует конфигурацию после подтверждённого изменения членства.
///
/// Ошибка организации списка не отменяет уже совершённое действие с сервером.
/// Клиенты в любом случае получают сигнал перечитать каталог и конфигурацию.
pub(crate) async fn reconcile_membership(state: &AppState, user_id: Uuid) {
    publish_membership_result(state, user_id, reconcile_snapshot(state, user_id).await).await;
}

async fn reconcile_snapshot(
    state: &AppState,
    user_id: Uuid,
) -> anyhow::Result<Option<LayoutSnapshot>> {
    let _guard = state.auth_store.lock_account_lifecycle(&user_id).await?;
    if state.auth_store.account_deletion(&user_id).await?.is_some() {
        return Ok(None);
    }
    let servers = state.server_store.list_servers(&user_id).await?;
    let ids = servers
        .iter()
        .map(|access| access.server.id)
        .collect::<Vec<_>>();
    let (snapshot, _, _) = state
        .layout_store
        .process(user_id, &ids, None, &state.layout_admission)
        .await?;
    Ok(Some(snapshot))
}

async fn publish_membership_result(
    state: &AppState,
    user_id: Uuid,
    result: anyhow::Result<Option<LayoutSnapshot>>,
) {
    match result {
        Ok(Some(snapshot)) => super::realtime::publish(state, user_id, &snapshot).await,
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(%user_id, %error, "failed to reconcile server layout membership")
        }
    }
    super::realtime::membership_changed(state, user_id).await;
}

/// Согласует участников удалённого сервера после ответа на запрос удаления.
/// Общий лимит процесса ограничивает параллелизм даже при нескольких удалениях.
pub(crate) async fn reconcile_deleted_membership(
    state: &AppState,
    server_id: Uuid,
    users: Vec<Uuid>,
) {
    use futures_util::{StreamExt, stream};
    tracing::debug!(%server_id, affected_users = users.len(), "reconciling deleted server membership");
    stream::iter(users)
        .for_each_concurrent(super::admission::BULK_CONCURRENCY, |user_id| async move {
            let _slot = state.layout_admission.bulk_slot().await;
            use std::time::Duration;
            const ATTEMPTS: usize = 3;
            for attempt in 1..=ATTEMPTS {
                let result = match tokio::time::timeout(Duration::from_secs(10), reconcile_snapshot(state, user_id)).await {
                    Ok(result) => result,
                    Err(error) => Err(error.into()),
                };
                if result.is_ok() || attempt == ATTEMPTS {
                    publish_membership_result(state, user_id, result).await;
                    break;
                }
                if let Err(error) = result {
                    tracing::warn!(%server_id, %user_id, attempt, %error, "retrying deleted server membership reconciliation");
                }
                tokio::time::sleep(Duration::from_millis(250 * attempt as u64)).await;
            }
        })
        .await;
    tracing::debug!(%server_id, "finished deleted server membership reconciliation");
}

#[cfg(test)]
mod tests;
