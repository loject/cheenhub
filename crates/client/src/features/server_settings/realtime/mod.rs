//! Realtime-запросы и подписки настроек сервера.

use cheenhub_contracts::realtime::{
    AssignServerMemberRole, KickServerInviteMember, KickServerMember, ListServerInvites,
    ListServerMembers, ListServerRoles, RealtimeEnvelope, RealtimeKind, RealtimeModule,
    RevokeServerInvite, RevokeServerMemberRole, SaveServerRoles, ServerInviteList,
    ServerInviteMemberKicked, ServerInviteRevoked, ServerKind, ServerMemberKicked,
    ServerMemberList, ServerMemberRoleAssigned, ServerMemberRoleRevoked, ServerRoleDraft,
    ServerRoleList, ServerRolesSaved, ServerTierChanged,
};

use futures_util::StreamExt;

use crate::features::realtime::{RealtimeError, RealtimeHandle};

mod tier_watch;
pub(super) use tier_watch::{TierWatchState, use_server_tier_watch};

/// Загружает приглашения сервера через realtime.
pub(super) async fn list_server_invites(
    realtime: &RealtimeHandle,
    server_id: String,
) -> Result<ServerInviteList, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::ListServerInvites),
            ListServerInvites { server_id },
        )
        .await
}

/// Загружает участников сервера через realtime.
pub(super) async fn list_server_members(
    realtime: &RealtimeHandle,
    server_id: String,
) -> Result<ServerMemberList, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::ListServerMembers),
            ListServerMembers { server_id },
        )
        .await
}

/// Отзывает приглашение сервера через realtime.
pub(super) async fn revoke_server_invite(
    realtime: &RealtimeHandle,
    server_id: String,
    code: String,
) -> Result<ServerInviteRevoked, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::RevokeServerInvite),
            RevokeServerInvite { server_id, code },
        )
        .await
}

/// Исключает участника, присоединившегося по приглашению.
pub(super) async fn kick_server_invite_member(
    realtime: &RealtimeHandle,
    server_id: String,
    invite_code: String,
    user_id: String,
) -> Result<ServerInviteMemberKicked, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::KickServerInviteMember),
            KickServerInviteMember {
                server_id,
                invite_code,
                user_id,
            },
        )
        .await
}

/// Исключает активного участника сервера.
pub(super) async fn kick_server_member(
    realtime: &RealtimeHandle,
    server_id: String,
    user_id: String,
    exclusion_duration_seconds: Option<u64>,
) -> Result<ServerMemberKicked, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::KickServerMember),
            KickServerMember {
                server_id,
                user_id,
                exclusion_duration_seconds,
            },
        )
        .await
}

/// Загружает роли сервера через realtime.
pub(super) async fn list_server_roles(
    realtime: &RealtimeHandle,
    server_id: String,
) -> Result<ServerRoleList, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::ListServerRoles),
            ListServerRoles { server_id },
        )
        .await
}

/// Сохраняет роли сервера через realtime.
pub(super) async fn save_server_roles(
    realtime: &RealtimeHandle,
    server_id: String,
    roles: Vec<ServerRoleDraft>,
) -> Result<ServerRolesSaved, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::SaveServerRoles),
            SaveServerRoles { server_id, roles },
        )
        .await
}

/// Назначает пользовательскую роль участнику сервера.
pub(super) async fn assign_server_member_role(
    realtime: &RealtimeHandle,
    server_id: String,
    user_id: String,
    role_id: String,
) -> Result<ServerMemberRoleAssigned, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::AssignServerMemberRole),
            AssignServerMemberRole {
                server_id,
                user_id,
                role_id,
            },
        )
        .await
}

/// Отзывает пользовательскую роль участника сервера.
pub(super) async fn revoke_server_member_role(
    realtime: &RealtimeHandle,
    server_id: String,
    user_id: String,
    role_id: String,
) -> Result<ServerMemberRoleRevoked, RealtimeError> {
    realtime
        .request(
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::RevokeServerMemberRole),
            RevokeServerMemberRole {
                server_id,
                user_id,
                role_id,
            },
        )
        .await
}

/// Декодирует событие изменения уровня тарифа сервера, отбрасывая события других серверов.
fn decode_server_tier_changed(
    envelope: RealtimeEnvelope,
    server_id: &str,
) -> Option<ServerTierChanged> {
    if envelope.module != RealtimeModule::Server
        || envelope.kind != RealtimeKind::Server(ServerKind::ServerTierChanged)
    {
        return None;
    }
    let event = serde_json::from_value::<ServerTierChanged>(envelope.payload).ok()?;
    if event.server_id != server_id {
        return None;
    }
    Some(event)
}

/// Подписывает настройки сервера на события изменения уровня тарифа этого сервера.
///
/// Полученные события превращаются в почтовый ящик для вызывающей функции; задача
/// завершается при падении отправителя, чтобы не держать подписку впустую.
pub(super) fn subscribe_server_tier_changed(
    realtime: &RealtimeHandle,
    server_id: String,
) -> futures_channel::mpsc::UnboundedReceiver<ServerTierChanged> {
    let events = realtime.subscribe_events();
    let (sender, receiver) = futures_channel::mpsc::unbounded();
    dioxus::prelude::spawn(async move {
        let mut events = events;
        while let Some(envelope) = events.next().await {
            let Some(event) = decode_server_tier_changed(envelope, &server_id) else {
                continue;
            };
            if sender.unbounded_send(event).is_err() {
                break;
            }
        }
    });
    receiver
}

#[cfg(test)]
mod tests;
