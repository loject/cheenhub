//! Voice chat presence application flows.

use cheenhub_contracts::realtime::{
    DirectMessageVoiceRoomsSnapshot, JoinDirectMessageVoiceRoom, JoinVoiceRoom, KickVoiceMember,
    LeaveDirectMessageVoiceRoom, LeaveVoiceRoom, ListDirectMessageVoiceRooms, ListServerVoiceRooms,
    RealtimeKind, RealtimeModule, ServerAudioBitrate, ServerVoiceRoomsSnapshot, VoiceChatKind,
    VoiceRoomSnapshot,
};
use cheenhub_contracts::rest::{AuthUser, ServerRoomKind};
use chrono::Utc;
use uuid::Uuid;

use crate::features::social::{self, DirectMessageVoiceAccess, SocialError};
use crate::features::voice_chat::infrastructure::{VoiceJoinConflict, VoicePresence};
use crate::state::AppState;

mod activity;
mod avatar;
mod call_history;
mod direct_call_push;
mod direct_calls;
mod fanout;
mod microphone;
mod network_quality;
mod output;
mod permissions;
mod presence;
mod privacy;
mod room_invites;
mod uplink;
mod video;

pub(crate) use activity::activity_snapshot;
pub(crate) use avatar::update_user_avatar;
pub(crate) use direct_calls::{
    cancel_direct_call, end_direct_call, list_direct_calls, respond_direct_call, start_direct_call,
};
use fanout::{
    direct_message_voice_target, fanout_removed_rooms, fanout_snapshot, participant_summary,
    room_snapshot, server_voice_target,
};
pub(crate) use microphone::set_microphone_state;
pub(crate) use network_quality::publish_network_quality;
#[cfg(test)]
use network_quality::{
    authorize_network_quality_publication_at, prepare_network_quality_broadcast,
};
pub(crate) use output::set_output_state;
pub(crate) use presence::{disconnect_realtime_stream, remove_deleted_server};
pub(crate) use privacy::terminate_contact_for_block;
pub(crate) use room_invites::{
    cancel_voice_room_invite, list_voice_room_invite_candidates, list_voice_room_invites,
    respond_voice_room_invite, send_voice_room_invite,
};
pub(crate) use uplink::{bind_microphone_uplink, issue_microphone_uplink_grant};
pub(crate) use video::stop_video_stream;

/// Входит в одну комнату с поддержкой голоса и возвращает текущий снимок участников.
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
    let server = state
        .server_store
        .find_server(&server_id)
        .await
        .map_err(VoiceChatApplicationError::Internal)?
        .ok_or_else(|| VoiceChatApplicationError::NotFound("Сервер не найден.".to_owned()))?;
    let target = server_voice_target(server_id, room_id);
    let auth_session_id = presence::authorize_join_transport(state, &session_id, user_id)?;
    let incoming = VoicePresence {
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
    let removed = state
        .voice_presence_store
        .try_join(
            incoming.clone(),
            request.voice_protocol_version >= 5 && request.confirm_disconnect_other_devices,
        )
        .await
        .map_err(|conflict| voice_join_conflict_error(conflict, request.voice_protocol_version))?;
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
    snapshot.audio_bitrate_bps = Some(server.audio_bitrate_bps);

    Ok(snapshot)
}

/// Покидает одну комнату с поддержкой голоса и возвращает текущий снимок участников.
pub(crate) async fn leave_room(
    state: &AppState,
    realtime_stream_id: Uuid,
    user_id: &Uuid,
    request: LeaveVoiceRoom,
) -> Result<VoiceRoomSnapshot, VoiceChatApplicationError> {
    let server_id = parse_id(&request.server_id, "Сервер не найден.")?;
    let room_id = parse_id(&request.room_id, "Комната не найдена.")?;
    let target = server_voice_target(server_id, room_id);
    let removed = state
        .voice_presence_store
        .leave_room(&realtime_stream_id, target.kind, &server_id, &room_id)
        .await;

    if removed.is_empty() {
        ensure_room_voice_available(state, user_id, &server_id, &room_id).await?;
        return Ok(room_snapshot(state, target).await);
    }

    let snapshot = room_snapshot(state, target).await;
    fanout_snapshot(state, target).await;

    Ok(snapshot)
}

/// Входит в голосовой звонок личного диалога и возвращает текущий снимок участников.
pub(crate) async fn join_direct_message_room(
    state: &AppState,
    realtime_stream_id: Uuid,
    session_id: Uuid,
    user: &AuthUser,
    user_id: &Uuid,
    request: JoinDirectMessageVoiceRoom,
) -> Result<VoiceRoomSnapshot, VoiceChatApplicationError> {
    let conversation_id = parse_id(&request.conversation_id, "Диалог не найден.")?;
    let (access, _contact_guard) =
        privacy::authorize_direct_media_join(state, user_id, &conversation_id).await?;
    let target = direct_message_voice_target(access.conversation_id);
    let auth_session_id = presence::authorize_join_transport(state, &session_id, user_id)?;
    let incoming = VoicePresence {
        microphone_enabled: request.microphone_enabled,
        output_muted: false,
        realtime_stream_id,
        session_id,
        auth_session_id,
        device_kind: request.device_kind,
        voice_protocol_version: request.voice_protocol_version,
        target_kind: target.kind,
        server_id: target.server_id,
        room_id: target.room_id,
        user_id: *user_id,
        nickname: user.nickname.clone(),
        avatar_url: user.avatar_url.clone(),
        joined_at: Utc::now(),
    };
    let removed = state
        .voice_presence_store
        .try_join(
            incoming.clone(),
            request.voice_protocol_version >= 5 && request.confirm_disconnect_other_devices,
        )
        .await
        .map_err(|conflict| voice_join_conflict_error(conflict, request.voice_protocol_version))?;
    presence::fanout_join_evictions(state, &removed, &incoming).await;

    tracing::info!(
        conversation_id = %access.conversation_id,
        user_id = %user_id,
        "joined direct message voice room"
    );
    fanout_removed_rooms(state, removed, Some(target)).await;
    let snapshot = room_snapshot(state, target).await;
    fanout_snapshot(state, target).await;

    Ok(snapshot)
}

/// Покидает голосовой звонок личного диалога и возвращает текущий снимок участников.
pub(crate) async fn leave_direct_message_room(
    state: &AppState,
    realtime_stream_id: Uuid,
    user_id: &Uuid,
    request: LeaveDirectMessageVoiceRoom,
) -> Result<VoiceRoomSnapshot, VoiceChatApplicationError> {
    let conversation_id = parse_id(&request.conversation_id, "Диалог не найден.")?;
    let target = direct_message_voice_target(conversation_id);
    let removed = state
        .voice_presence_store
        .leave_room(
            &realtime_stream_id,
            target.kind,
            &target.server_id,
            &target.room_id,
        )
        .await;

    if removed.is_empty() {
        ensure_direct_message_voice_available(state, user_id, &conversation_id).await?;
        direct_calls::end_direct_call_for_presence(state, user_id, &conversation_id).await;
        return Ok(room_snapshot(state, target).await);
    }

    tracing::info!(
        conversation_id = %conversation_id,
        user_id = %user_id,
        "left direct message voice room"
    );
    direct_calls::end_direct_call_for_presence(state, user_id, &conversation_id).await;
    let snapshot = room_snapshot(state, target).await;
    fanout_snapshot(state, target).await;

    Ok(snapshot)
}

/// Кикает одного участника из голосовой комнаты, если у запрашивающего пользователя есть право.
pub(crate) async fn kick_member(
    state: &AppState,
    kicker_user_id: &Uuid,
    request: KickVoiceMember,
) -> Result<VoiceRoomSnapshot, VoiceChatApplicationError> {
    let server_id = parse_id(&request.server_id, "Сервер не найден.")?;
    let room_id = parse_id(&request.room_id, "Комната не найдена.")?;
    let target_user_id = parse_id(&request.user_id, "Пользователь не найден.")?;

    if *kicker_user_id == target_user_id {
        return Err(VoiceChatApplicationError::BadRequest(
            "Нельзя кикнуть самого себя.".to_owned(),
        ));
    }

    if !permissions::user_can_kick_voice(state, kicker_user_id, &server_id)
        .await
        .map_err(VoiceChatApplicationError::Internal)?
    {
        return Err(VoiceChatApplicationError::Unauthorized(
            "Недостаточно прав для кика из голосовой комнаты.".to_owned(),
        ));
    }

    let removed = state
        .voice_presence_store
        .kick_user_from_room(&target_user_id, &server_id, &room_id)
        .await;

    if removed.is_empty() {
        return Err(VoiceChatApplicationError::NotFound(
            "Пользователь не находится в этой голосовой комнате.".to_owned(),
        ));
    }

    let target = server_voice_target(server_id, room_id);
    let snapshot = room_snapshot(state, target).await;
    fanout_snapshot(state, target).await;

    Ok(snapshot)
}

/// Перечисляет активные снимки участников голосовых комнат одного сервера.
pub(crate) async fn list_server_voice_rooms(
    state: &AppState,
    user_id: &Uuid,
    request: ListServerVoiceRooms,
) -> Result<ServerVoiceRoomsSnapshot, VoiceChatApplicationError> {
    let server_id = parse_id(&request.server_id, "Сервер не найден.")?;
    if !permissions::user_has_server_access(state, user_id, &server_id)
        .await
        .map_err(VoiceChatApplicationError::Internal)?
    {
        return Err(VoiceChatApplicationError::Unauthorized(
            "Нет доступа к этому серверу.".to_owned(),
        ));
    }

    let rooms = state
        .voice_presence_store
        .server_room_participants(&server_id)
        .await
        .into_iter()
        .map(|(room_id, participants)| VoiceRoomSnapshot {
            server_id: server_id.to_string(),
            room_id: room_id.to_string(),
            participants: participants.iter().map(participant_summary).collect(),
            self_session_id: None,
            audio_bitrate_bps: None,
        })
        .collect::<Vec<_>>();

    tracing::debug!(
        server_id = %server_id,
        active_voice_rooms = rooms.len(),
        "listed server voice room participants"
    );

    Ok(ServerVoiceRoomsSnapshot {
        server_id: server_id.to_string(),
        rooms,
    })
}

/// Перечисляет активные голосовые звонки личных диалогов пользователя.
pub(crate) async fn list_direct_message_voice_rooms(
    state: &AppState,
    user_id: &Uuid,
    _request: ListDirectMessageVoiceRooms,
) -> Result<DirectMessageVoiceRoomsSnapshot, VoiceChatApplicationError> {
    let conversations = social::direct_message_voice_accesses_for_user(state, user_id)
        .await
        .map_err(social_error)?;
    let mut rooms = Vec::new();
    for conversation in conversations {
        let target = direct_message_voice_target(conversation.conversation_id);
        let snapshot = room_snapshot(state, target).await;
        if !snapshot.participants.is_empty() {
            rooms.push(snapshot);
        }
    }

    tracing::debug!(
        user_id = %user_id,
        active_direct_message_voice_rooms = rooms.len(),
        "listed direct message voice room participants"
    );

    Ok(DirectMessageVoiceRoomsSnapshot { rooms })
}

/// Обновляет активные снимки голосового присутствия после изменения никнейма профиля.
pub(crate) async fn update_user_nickname(state: &AppState, user_id: &Uuid, nickname: String) {
    let rooms = state
        .voice_presence_store
        .update_user_nickname(user_id, nickname)
        .await;
    if rooms.is_empty() {
        return;
    }

    tracing::info!(
        user_id = %user_id,
        rooms = rooms.len(),
        "updated active voice presence nickname"
    );
    for target in rooms {
        fanout_snapshot(state, target).await;
    }
}

/// Возвращает совместимую ошибку для клиента, который не поддерживает подтверждение смены устройства.
fn voice_join_conflict_error(
    conflict: VoiceJoinConflict,
    voice_protocol_version: u8,
) -> VoiceChatApplicationError {
    if voice_protocol_version < 5 {
        tracing::warn!(
            voice_protocol_version,
            ?conflict,
            "legacy voice client must update before resolving device conflict"
        );
        VoiceChatApplicationError::BadRequest(
            "Обновите CheenHub, чтобы переключаться между голосовыми устройствами.".to_owned(),
        )
    } else {
        VoiceChatApplicationError::JoinConflict(conflict)
    }
}

/// Ошибка приложения голосового чата.
#[derive(Debug)]
pub(crate) enum VoiceChatApplicationError {
    /// Запрошенное переключение голосового устройства ожидает подтверждения.
    JoinConflict(VoiceJoinConflict),
    /// Форма запроса или целевой ресурс недействительны.
    BadRequest(String),
    /// Пользователь не может получить доступ к запрошенной голосовой комнате.
    Unauthorized(String),
    /// Запрошенный ресурс не найден.
    NotFound(String),
    /// Неожиданная внутренняя ошибка.
    Internal(anyhow::Error),
}

async fn ensure_room_voice_available(
    state: &AppState,
    user_id: &Uuid,
    server_id: &Uuid,
    room_id: &Uuid,
) -> Result<(), VoiceChatApplicationError> {
    let Some(room) = state
        .server_store
        .find_server_room(server_id, room_id)
        .await
        .map_err(VoiceChatApplicationError::Internal)?
    else {
        return Err(VoiceChatApplicationError::NotFound(
            "Комната не найдена.".to_owned(),
        ));
    };
    if room.kind == ServerRoomKind::Text {
        return Err(VoiceChatApplicationError::BadRequest(
            "В этой комнате нет голосового чата.".to_owned(),
        ));
    }
    if permissions::user_has_server_access(state, user_id, server_id)
        .await
        .map_err(VoiceChatApplicationError::Internal)?
    {
        Ok(())
    } else {
        Err(VoiceChatApplicationError::Unauthorized(
            "Нет доступа к этой комнате.".to_owned(),
        ))
    }
}

async fn ensure_direct_message_voice_available(
    state: &AppState,
    user_id: &Uuid,
    conversation_id: &Uuid,
) -> Result<DirectMessageVoiceAccess, VoiceChatApplicationError> {
    social::direct_message_voice_access(state, user_id, conversation_id)
        .await
        .map_err(social_error)
}

fn social_error(error: SocialError) -> VoiceChatApplicationError {
    match error {
        SocialError::BadRequest(message) => VoiceChatApplicationError::BadRequest(message),
        SocialError::Unauthorized(message) | SocialError::Conflict(message) => {
            VoiceChatApplicationError::Unauthorized(message)
        }
        SocialError::NotFound(message) => VoiceChatApplicationError::NotFound(message),
        SocialError::Internal(error) => VoiceChatApplicationError::Internal(error),
    }
}

fn parse_id(value: &str, message: &str) -> Result<Uuid, VoiceChatApplicationError> {
    Uuid::parse_str(value).map_err(|_| VoiceChatApplicationError::BadRequest(message.to_owned()))
}

/// Рассылает актуальный целевой битрейт Opus-аудио всем активным голосовым сессиям сервера.
pub(crate) async fn broadcast_server_audio_bitrate(
    state: &AppState,
    server_id: &Uuid,
    audio_bitrate_bps: u32,
) {
    let stream_ids = crate::features::servers::realtime::server_recipients(
        state,
        RealtimeModule::VoiceChat,
        server_id,
    )
    .await
    .iter()
    .map(|recipient| recipient.stream_id)
    .collect::<Vec<_>>();

    tracing::info!(
        server_id = %server_id,
        audio_bitrate_bps,
        recipients = stream_ids.len(),
        "broadcasting server voice audio bitrate update"
    );

    state
        .realtime_hub
        .fanout_to_streams(
            RealtimeModule::VoiceChat,
            server_id,
            RealtimeKind::VoiceChat(VoiceChatKind::ServerAudioBitrateUpdated),
            &stream_ids,
            ServerAudioBitrate {
                server_id: server_id.to_string(),
                audio_bitrate_bps,
            },
        )
        .await;
}

#[cfg(test)]
mod tests;
