//! Хранение системной идентичности сервера в in-memory окружении.

use std::sync::Mutex;
use uuid::Uuid;

use cheenhub_contracts::rest::ServerRoomKind;
use chrono::Utc;

use crate::features::server_subscriptions::domain::DEFAULT_SERVER_AUDIO_BITRATE_BPS;
use crate::features::servers::domain::{
    Server, ServerAccess, ServerRoomWriteAccess, ServerSystemAccount,
};
use crate::features::servers::infrastructure::in_memory::InMemoryState;

/// Публикует начальные данные сервера одновременно под одной блокировкой.
pub(super) fn create_server(
    shared: &Mutex<InMemoryState>,
    owner: &Uuid,
    name: String,
    initial_room_name: String,
) -> anyhow::Result<Server> {
    let mut state = shared
        .lock()
        .map_err(|_| anyhow::anyhow!("in-memory server store lock poisoned"))?;
    let server = insert_server(&mut state, owner, name);
    super::in_memory_members::insert_member(&mut state, &server.id, owner);
    super::in_memory_rooms::insert_room(
        &mut state,
        &server.id,
        initial_room_name,
        ServerRoomKind::TextAndVoice,
        ServerRoomWriteAccess::all_members(),
    );
    Ok(server)
}

/// Вставляет сервер и его системную учётную запись под блокировкой вызывающего кода.
pub(super) fn insert_server(state: &mut InMemoryState, owner: &Uuid, name: String) -> Server {
    let now = Utc::now();
    let server = Server {
        id: Uuid::new_v4(),
        owner_user_id: *owner,
        name,
        avatar_image_id: None,
        audio_bitrate_bps: DEFAULT_SERVER_AUDIO_BITRATE_BPS,
        created_at: now,
        updated_at: now,
    };
    state.system_accounts.push(ServerSystemAccount {
        id: server.id,
        nickname: server.name.clone(),
        avatar_image_id: server.avatar_image_id,
    });
    state.servers.push(server.clone());
    server
}

pub(super) fn list_servers(
    state: &Mutex<InMemoryState>,
    user_id: &Uuid,
) -> anyhow::Result<Vec<ServerAccess>> {
    let state = state
        .lock()
        .map_err(|_| anyhow::anyhow!("in-memory server store lock poisoned"))?;
    let mut result = state
        .servers
        .iter()
        .filter(|server| server.owner_user_id == *user_id)
        .cloned()
        .map(|server| ServerAccess {
            server,
            is_member: true,
        })
        .collect::<Vec<_>>();
    let joined_ids = state
        .members
        .iter()
        .filter(|member| member.user_id == *user_id && member.left_at.is_none())
        .map(|member| member.server_id)
        .filter(|id| !result.iter().any(|access| access.server.id == *id))
        .collect::<Vec<_>>();
    result.extend(
        state
            .servers
            .iter()
            .filter(|server| joined_ids.contains(&server.id))
            .cloned()
            .map(|server| ServerAccess {
                server,
                is_member: true,
            }),
    );
    Ok(result)
}

pub(super) fn find_owned(
    state: &Mutex<InMemoryState>,
    server_id: &Uuid,
    owner_id: &Uuid,
) -> anyhow::Result<Option<ServerSystemAccount>> {
    let state = state
        .lock()
        .map_err(|_| anyhow::anyhow!("in-memory server store lock poisoned"))?;
    if !state
        .servers
        .iter()
        .any(|server| server.id == *server_id && server.owner_user_id == *owner_id)
    {
        return Ok(None);
    }
    Ok(state
        .system_accounts
        .iter()
        .find(|account| account.id == *server_id)
        .cloned())
}

pub(super) fn find_for_server(
    state: &Mutex<InMemoryState>,
    server_id: &Uuid,
) -> anyhow::Result<Option<ServerSystemAccount>> {
    let state = state
        .lock()
        .map_err(|_| anyhow::anyhow!("in-memory server store lock poisoned"))?;
    Ok(state
        .system_accounts
        .iter()
        .find(|account| account.id == *server_id)
        .cloned())
}

pub(super) fn update_nickname(
    state: &Mutex<InMemoryState>,
    server_id: &Uuid,
    owner_id: &Uuid,
    nickname: String,
) -> anyhow::Result<Option<ServerSystemAccount>> {
    let mut state = state
        .lock()
        .map_err(|_| anyhow::anyhow!("in-memory server store lock poisoned"))?;
    if !state
        .servers
        .iter()
        .any(|server| server.id == *server_id && server.owner_user_id == *owner_id)
    {
        return Ok(None);
    }
    let Some(account) = state
        .system_accounts
        .iter_mut()
        .find(|account| account.id == *server_id)
    else {
        anyhow::bail!("server {server_id} has no system account");
    };
    account.nickname = nickname;
    Ok(Some(account.clone()))
}

pub(super) fn update_avatar(
    state: &Mutex<InMemoryState>,
    server_id: &Uuid,
    owner_id: &Uuid,
    avatar_id: Uuid,
) -> anyhow::Result<Option<Server>> {
    let mut state = state
        .lock()
        .map_err(|_| anyhow::anyhow!("in-memory server store lock poisoned"))?;
    let Some(server) = state
        .servers
        .iter_mut()
        .find(|server| server.id == *server_id && server.owner_user_id == *owner_id)
    else {
        return Ok(None);
    };
    server.avatar_image_id = Some(avatar_id);
    server.updated_at = chrono::Utc::now();
    let result = server.clone();
    let Some(account) = state
        .system_accounts
        .iter_mut()
        .find(|account| account.id == *server_id)
    else {
        anyhow::bail!("server {server_id} has no system account");
    };
    account.avatar_image_id = Some(avatar_id);
    Ok(Some(result))
}
