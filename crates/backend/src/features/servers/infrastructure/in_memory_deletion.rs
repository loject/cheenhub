//! Удаление сервера и всех связанных записей в in-memory-хранилище.

use uuid::Uuid;

use super::in_memory::InMemoryState;

/// Удаляет сервер вместе с комнатами, участниками, приглашениями и ролями.
///
/// Возвращает владельца и активных участников под той же блокировкой,
/// либо None, если сервер не найден или принадлежит другому пользователю.
pub(super) fn delete_owned_server(
    state: &mut InMemoryState,
    server_id: &Uuid,
    owner_user_id: &Uuid,
) -> Option<Vec<Uuid>> {
    let index = state
        .servers
        .iter()
        .position(|server| server.id == *server_id && server.owner_user_id == *owner_user_id)?;

    let mut affected_users = state
        .members
        .iter()
        .filter(|member| member.server_id == *server_id && member.left_at.is_none())
        .map(|member| member.user_id)
        .collect::<Vec<_>>();
    affected_users.push(*owner_user_id);
    affected_users.sort_unstable();
    affected_users.dedup();
    state.servers.remove(index);
    state
        .system_accounts
        .retain(|account| account.id != *server_id);
    // Приглашения удаляются вместе с их использованиями: без приглашения строка
    // использования не может указать, по какой ссылке пришёл участник.
    let invite_ids = state
        .invites
        .iter()
        .filter(|invite| invite.server_id == *server_id)
        .map(|invite| invite.id)
        .collect::<Vec<_>>();
    state
        .invites
        .retain(|invite| invite.server_id != *server_id);
    state
        .invite_uses
        .retain(|invite_use| !invite_ids.contains(&invite_use.invite_id));
    state
        .members
        .retain(|member| member.server_id != *server_id);
    state
        .exclusions
        .retain(|exclusion| exclusion.server_id != *server_id);
    state.rooms.retain(|room| room.server_id != *server_id);
    state.roles.retain(|role| role.server_id != *server_id);
    state
        .member_roles
        .retain(|(member_server_id, _, _, _)| *member_server_id != *server_id);

    Some(affected_users)
}

#[cfg(test)]
mod tests;
