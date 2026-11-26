//! Realtime-адаптер управления серверами.

use cheenhub_contracts::realtime::{
    AssignServerMemberRole, AuthorRolesChanged, KickServerInviteMember, KickServerMember,
    ListServerInvites, ListServerMembers, ListServerRoles, RealtimeEnvelope, RealtimeKind,
    RealtimeModule, RejectionCode, RevokeServerInvite, RevokeServerMemberRole, SaveServerRoles,
    ServerKind, ServerRoleEntry, TextChatKind,
};
use uuid::Uuid;

use crate::features::servers::application;
use crate::features::servers::error::ServerError;
use crate::realtime::EnvelopeSink;
use crate::realtime::hub::RealtimeRecipient;
use crate::realtime::protocol::{
    decode_payload, require_request_id, send_rejection, write_envelope,
};
use crate::state::AppState;

/// Отбирает потоки сервера, используя политику членства модуля Servers.
///
/// Временный путь до появления in-memory подписок; транспортный Hub не делает SQL.
pub(crate) async fn server_recipients(
    state: &AppState,
    module: RealtimeModule,
    server_id: &Uuid,
) -> Vec<RealtimeRecipient> {
    let candidates = state.realtime_hub.module_recipients(module);
    filter_server_recipients(state, module, server_id, candidates).await
}

/// Оставляет только потоки, чьи владельцы по-прежнему имеют доступ к серверу.
pub(crate) async fn filter_server_recipients(
    state: &AppState,
    module: RealtimeModule,
    server_id: &Uuid,
    candidates: Vec<RealtimeRecipient>,
) -> Vec<RealtimeRecipient> {
    let mut recipients = Vec::new();

    for candidate in candidates {
        match application::user_has_server_access(state, &candidate.user_id, server_id).await {
            Ok(true) => recipients.push(candidate),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(
                    stream_id = %candidate.stream_id,
                    ?module,
                    user_id = %candidate.user_id,
                    %server_id,
                    %error,
                    "failed to evaluate server realtime recipient; invalidating transport"
                );
                state.realtime_hub.invalidate_stream(&candidate.stream_id);
            }
        }
    }

    recipients
}

/// Оповещает активные подключения сервера, не отправляя карту назначений всех участников.
pub(crate) async fn fanout_author_roles_changed(
    state: &AppState,
    server_id: &Uuid,
    user_id: Option<Uuid>,
    roles: Option<Vec<ServerRoleEntry>>,
) {
    let recipients = server_recipients(state, RealtimeModule::TextChat, server_id).await;
    let stream_ids = recipients
        .iter()
        .map(|recipient| recipient.stream_id)
        .collect::<Vec<_>>();
    state
        .realtime_hub
        .fanout_to_streams(
            RealtimeModule::TextChat,
            server_id,
            RealtimeKind::TextChat(TextChatKind::AuthorRolesChanged),
            &stream_ids,
            AuthorRolesChanged {
                server_id: server_id.to_string(),
                user_id: user_id.map(|id| id.to_string()),
                roles,
            },
        )
        .await;
}

/// Обрабатывает один конверт модуля управления серверами.
pub(crate) async fn handle(
    state: &AppState,
    user_id: &Uuid,
    stream_id: Uuid,
    send: &EnvelopeSink,
    envelope: RealtimeEnvelope,
) -> anyhow::Result<()> {
    match envelope.kind {
        RealtimeKind::Server(ServerKind::WatchServerTier | ServerKind::UnwatchServerTier) => {
            crate::features::server_subscriptions::realtime::handle_watch(
                state, user_id, stream_id, send, envelope,
            )
            .await
        }
        RealtimeKind::Server(ServerKind::ListServerMembers) => {
            let request_id = require_request_id(&envelope)?;
            let payload: ListServerMembers = decode_payload(&envelope)?;
            match application::list_server_members(state, user_id, payload).await {
                Ok(response) => {
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerMemberList),
                        Some(request_id),
                        response,
                    )
                    .await
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(ServerKind::ListServerInvites) => {
            let request_id = require_request_id(&envelope)?;
            let payload: ListServerInvites = decode_payload(&envelope)?;
            match application::list_server_invites(state, user_id, payload).await {
                Ok(response) => {
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerInviteList),
                        Some(request_id),
                        response,
                    )
                    .await
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(ServerKind::RevokeServerInvite) => {
            let request_id = require_request_id(&envelope)?;
            let payload: RevokeServerInvite = decode_payload(&envelope)?;
            match application::revoke_server_invite(state, user_id, payload).await {
                Ok(response) => {
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerInviteRevoked),
                        Some(request_id),
                        response,
                    )
                    .await
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(ServerKind::KickServerInviteMember) => {
            let request_id = require_request_id(&envelope)?;
            let payload: KickServerInviteMember = decode_payload(&envelope)?;
            match application::kick_server_invite_member(state, user_id, payload).await {
                Ok(response) => {
                    let server_id = Uuid::parse_str(&response.server_id)?;
                    let member_id = Uuid::parse_str(&response.user_id)?;
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerInviteMemberKicked),
                        Some(request_id),
                        response,
                    )
                    .await?;
                    fanout_author_roles_changed(state, &server_id, Some(member_id), None).await;
                    Ok(())
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(ServerKind::KickServerMember) => {
            let request_id = require_request_id(&envelope)?;
            let payload: KickServerMember = decode_payload(&envelope)?;
            match application::kick_server_member(state, user_id, payload).await {
                Ok(response) => {
                    let server_id = Uuid::parse_str(&response.server_id)?;
                    let member_id = Uuid::parse_str(&response.user_id)?;
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerMemberKicked),
                        Some(request_id),
                        response,
                    )
                    .await?;
                    fanout_author_roles_changed(state, &server_id, Some(member_id), None).await;
                    Ok(())
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(ServerKind::ListServerRoles) => {
            let request_id = require_request_id(&envelope)?;
            let payload: ListServerRoles = decode_payload(&envelope)?;
            match application::list_server_roles(state, user_id, payload).await {
                Ok(response) => {
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerRoleList),
                        Some(request_id),
                        response,
                    )
                    .await
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(ServerKind::SaveServerRoles) => {
            let request_id = require_request_id(&envelope)?;
            let payload: SaveServerRoles = decode_payload(&envelope)?;
            match application::save_server_roles(state, user_id, payload).await {
                Ok(response) => {
                    let server_id = Uuid::parse_str(&response.server_id)?;
                    let roles = response.roles.clone();
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerRolesSaved),
                        Some(request_id),
                        response,
                    )
                    .await?;
                    fanout_author_roles_changed(state, &server_id, None, Some(roles)).await;
                    Ok(())
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(ServerKind::AssignServerMemberRole) => {
            let request_id = require_request_id(&envelope)?;
            let payload: AssignServerMemberRole = decode_payload(&envelope)?;
            match application::assign_server_member_role(state, user_id, payload).await {
                Ok(response) => {
                    let server_id = Uuid::parse_str(&response.server_id)?;
                    let member_id = Uuid::parse_str(&response.user_id)?;
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerMemberRoleAssigned),
                        Some(request_id),
                        response,
                    )
                    .await?;
                    fanout_author_roles_changed(state, &server_id, Some(member_id), None).await;
                    Ok(())
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(ServerKind::RevokeServerMemberRole) => {
            let request_id = require_request_id(&envelope)?;
            let payload: RevokeServerMemberRole = decode_payload(&envelope)?;
            match application::revoke_server_member_role(state, user_id, payload).await {
                Ok(response) => {
                    let server_id = Uuid::parse_str(&response.server_id)?;
                    let member_id = Uuid::parse_str(&response.user_id)?;
                    write_envelope(
                        send,
                        RealtimeModule::Server,
                        RealtimeKind::Server(ServerKind::ServerMemberRoleRevoked),
                        Some(request_id),
                        response,
                    )
                    .await?;
                    fanout_author_roles_changed(state, &server_id, Some(member_id), None).await;
                    Ok(())
                }
                Err(error) => reject_server_error(send, Some(request_id), error).await,
            }
        }
        RealtimeKind::Server(_) => {
            send_rejection(
                send,
                envelope.request_id,
                RejectionCode::UnsupportedMessage,
                "Unsupported server management message.",
            )
            .await
        }
        _ => {
            send_rejection(
                send,
                envelope.request_id,
                RejectionCode::BadRequest,
                "Realtime kind does not belong to server module.",
            )
            .await
        }
    }
}

async fn reject_server_error(
    send: &EnvelopeSink,
    request_id: Option<Uuid>,
    error: ServerError,
) -> anyhow::Result<()> {
    match error {
        ServerError::BadRequest(message) => {
            send_rejection(send, request_id, RejectionCode::BadRequest, &message).await
        }
        ServerError::NotFound(message) => {
            send_rejection(send, request_id, RejectionCode::BadRequest, &message).await
        }
        ServerError::Unauthorized(message) => {
            send_rejection(send, request_id, RejectionCode::Unauthorized, &message).await
        }
        ServerError::Internal(error) => {
            tracing::error!(%error, "server management realtime request failed");
            send_rejection(
                send,
                request_id,
                RejectionCode::InternalError,
                "Не удалось выполнить действие сервера.",
            )
            .await
        }
    }
}
