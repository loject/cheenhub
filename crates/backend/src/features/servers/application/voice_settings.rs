//! Настройки качества голоса сервера.

use cheenhub_contracts::media::VOICE_AUDIO_BITRATE_MIN_BPS;
use cheenhub_contracts::rest::ServerVoiceSettings;
use uuid::Uuid;

use crate::features::servers::error::ServerError;
use crate::state::AppState;

use super::support::{current_user_id, owned_server, parse_server_id, server_for_member_or_owner};

/// Возвращает настройки качества голоса сервера для участника или владельца.
pub(crate) async fn get_voice_settings(
    state: &AppState,
    access_token: &str,
    server_id: String,
) -> Result<ServerVoiceSettings, ServerError> {
    let user_id = current_user_id(state, access_token).await?;
    let server_id = parse_server_id(server_id)?;
    let server = server_for_member_or_owner(state, &server_id, &user_id).await?;

    Ok(ServerVoiceSettings {
        audio_bitrate_bps: server.audio_bitrate_bps,
    })
}

/// Обновляет настройки качества голоса сервера, принадлежащего текущему пользователю.
///
/// Битрейт ограничивается максимальным лимитом уровня сервера: значение вне диапазона
/// `[VOICE_AUDIO_BITRATE_MIN_BPS, tier_max]` отклоняется с `BadRequest`. После сохранения
/// сервер рассылает актуальный эффектный битрейт (`min(stored, tier_max)`), чтобы живое
/// вещание получило лимит уровня, а не сохранённое значение.
///
/// # Errors
/// Возвращает `BadRequest` при битрейте вне диапазона, `Internal` при сбое хранилища или
/// чтения уровня, `Unauthorized`/`NotFound` по общим правилам серверного слоя.
pub(crate) async fn update_voice_settings(
    state: &AppState,
    access_token: &str,
    server_id: String,
    request: ServerVoiceSettings,
) -> Result<ServerVoiceSettings, ServerError> {
    let user_id = current_user_id(state, access_token).await?;
    let server_id = parse_server_id(server_id)?;
    owned_server(state, &server_id, &user_id).await?;
    let state = state.clone();
    let access_token = access_token.to_owned();
    let slot = state
        .server_quality_changes
        .try_reserve_user(server_id, user_id)?;
    // Завершаем публикацию даже при закрытии HTTP-запроса после записи.
    tokio::spawn(async move {
        let _quality = state.server_quality_changes.lock(server_id).await;
        let owner_user_id = current_user_id(&state, &access_token).await.inspect_err(|_| {
            tracing::debug!(%server_id, "rejected queued voice settings update after authorization check");
        })?;
        let (settings, publication) = save_voice_settings(&state, server_id, owner_user_id, request, slot).await?;
        drop(_quality);
        if let Err(error) = publication.await { tracing::error!(%server_id, %error, "quality publication task failed"); }
        Ok(settings)
    })
    .await
    .map_err(anyhow::Error::from)?
}

async fn save_voice_settings(
    state: &AppState,
    server_id: Uuid,
    owner_user_id: Uuid,
    request: ServerVoiceSettings,
    slot: crate::features::server_subscriptions::application::QualityPublicationSlot,
) -> Result<(ServerVoiceSettings, tokio::task::JoinHandle<()>), ServerError> {
    let server = owned_server(state, &server_id, &owner_user_id).await?;

    let tier =
        crate::features::server_subscriptions::application::tier_for_server(state, &server.id)
            .await?;
    let tier_max_bps = tier.limits.audio_bitrate_max_bps;

    if !(VOICE_AUDIO_BITRATE_MIN_BPS..=tier_max_bps).contains(&request.audio_bitrate_bps) {
        tracing::debug!(%server_id, %owner_user_id, requested_bps = request.audio_bitrate_bps, tier_max_bps, "rejected voice bitrate outside tier limits");
        return Err(ServerError::BadRequest(format!(
            "Битрейт должен быть в диапазоне от {} до {} кбит/с.",
            VOICE_AUDIO_BITRATE_MIN_BPS / 1_000,
            tier_max_bps / 1_000
        )));
    }

    let updated = state
        .server_store
        .update_server_audio_bitrate(&server.id, &owner_user_id, request.audio_bitrate_bps)
        .await
        .map_err(ServerError::Internal)?
        .ok_or_else(|| ServerError::NotFound("Сервер не найден или недоступен.".to_owned()))?;

    let effective_bps = updated.audio_bitrate_bps.min(tier_max_bps);

    tracing::info!(
        server_id = %updated.id,
        user_id = %owner_user_id,
        audio_bitrate_bps = updated.audio_bitrate_bps,
        effective_audio_bitrate_bps = effective_bps,
        "updated server voice settings"
    );

    let revision = state.server_quality_changes.next_revision();
    state
        .voice_presence_store
        .update_server_limits(&updated.id, tier.limits, effective_bps)
        .await;
    let stored_audio_bitrate_bps = updated.audio_bitrate_bps;
    let publication_state = state.clone();
    let publication = state.server_quality_changes.enqueue(slot, async move {
        crate::features::voice_chat::application::broadcast_server_audio_bitrate(
            &publication_state,
            &server_id,
            effective_bps,
            Some(tier.limits),
            revision,
        )
        .await;
        crate::features::server_subscriptions::realtime::broadcast_server_tier_changed(
            &publication_state,
            &server_id,
            &tier,
            stored_audio_bitrate_bps,
            revision,
        )
        .await;
    });
    Ok((
        ServerVoiceSettings {
            audio_bitrate_bps: updated.audio_bitrate_bps,
        },
        publication,
    ))
}
