//! Вход в серверную голосовую комнату.

use cheenhub_contracts::realtime::{JoinVoiceRoom, VoiceRoomSnapshot};
use cheenhub_contracts::rest::AuthUser;
use chrono::Utc;
use uuid::Uuid;

use crate::features::server_subscriptions::application::tier_for_server;
use crate::features::voice_chat::infrastructure::VoicePresence;
use crate::state::AppState;

use super::fanout::{fanout_snapshot, room_snapshot, server_voice_target};
use super::presence;
use super::{
    VoiceChatApplicationError, ensure_room_voice_available, parse_id, voice_join_conflict_error,
};

/// Входит в одну комнату с поддержкой голоса и возвращает текущий снимок участников.
///
/// Ответ и медиатракт используют один начальный видеолимит. Изменения тарифа обновляют присутствие.
/// Битрейт микрофона может измениться после входа через realtime-событие.
pub(crate) async fn join_room(
    state: &AppState,
    realtime_stream_id: Uuid,
    session_id: Uuid,
    user: &AuthUser,
    user_id: &Uuid,
    request: JoinVoiceRoom,
) -> Result<VoiceRoomSnapshot, VoiceChatApplicationError> {
    let server_id = parse_id(&request.server_id, "Сервер не найден.")?;
    let room_id = parse_id(&request.room_id, "Комната не найдена.")?;
    ensure_room_voice_available(state, user_id, &server_id, &room_id).await?;
    // Качество и регистрация presence должны относиться к одной версии лимитов.
    // После регистрации освобождаем замок до сетевой рассылки.
    let quality = state.server_quality_changes.lock(server_id).await;
    ensure_room_voice_available(state, user_id, &server_id, &room_id).await?;
    let (tier, effective_audio_bitrate) = {
        let server = state
            .server_store
            .find_server(&server_id)
            .await
            .map_err(VoiceChatApplicationError::Internal)?
            .ok_or_else(|| VoiceChatApplicationError::NotFound("Сервер не найден.".to_owned()))?;
        // Уровень и эффектный битрейт вычисляем до регистрации присутствия: при ошибке
        // чтения уровня клиент получил бы отказ, но пользователь остался бы присутствующим
        // в комнате без возможности управлять подключением.
        let tier = tier_for_server(state, &server_id)
            .await
            .map_err(VoiceChatApplicationError::Internal)?;
        let effective_audio_bitrate = server
            .audio_bitrate_bps
            .min(tier.limits.audio_bitrate_max_bps);
        (tier, effective_audio_bitrate)
    };
    let target = server_voice_target(server_id, room_id);
    let auth_session_id = presence::authorize_join_transport(state, &session_id, user_id)?;
    let incoming = VoicePresence {
        video_limits: Some(tier.limits),
        microphone_budget: Default::default(),
        microphone_enabled: request.microphone_enabled,
        output_muted: false,
        realtime_stream_id,
        session_id,
        auth_session_id,
        device_kind: request.device_kind,
        voice_protocol_version: request.voice_protocol_version,
        target_kind: target.kind,
        server_id,
        room_id,
        user_id: *user_id,
        nickname: user.nickname.clone(),
        avatar_url: user.avatar_url.clone(),
        joined_at: Utc::now(),
    };
    incoming
        .microphone_budget
        .set_limit(effective_audio_bitrate);
    let removed = state
        .voice_presence_store
        .try_join(
            incoming.clone(),
            request.voice_protocol_version >= 5 && request.confirm_disconnect_other_devices,
        )
        .await
        .map_err(|conflict| voice_join_conflict_error(conflict, request.voice_protocol_version))?;
    let quality_revision = state.server_quality_changes.revision();
    drop(quality);
    presence::fanout_join_evictions(state, &removed, &incoming).await;

    // Удаление могло завершиться после проверки доступа, но до записи presence.
    let available = state
        .server_store
        .find_server(&server_id)
        .await
        .map(|server| server.is_some());
    presence::finish_server_join(state, realtime_stream_id, target, removed, available).await?;
    let mut snapshot = room_snapshot(state, target).await;
    fanout_snapshot(state, target).await;
    snapshot.audio_bitrate_bps = Some(effective_audio_bitrate);
    snapshot.limits = Some(tier.limits);
    snapshot.quality_revision = Some(quality_revision);
    tracing::debug!(%server_id, %room_id, %user_id, level = tier.level, "selected video limits for voice presence");

    Ok(snapshot)
}
