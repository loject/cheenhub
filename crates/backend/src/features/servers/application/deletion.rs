//! Удаление сервера вместе с его содержимым.

use crate::features::servers::error::ServerError;
use crate::state::AppState;
use uuid::Uuid;

use super::support::{current_user_id, owned_server, parse_server_id, server_for_room_manager};

/// Удаляет сервер, принадлежащий текущему пользователю.
///
/// Удаление необратимо: вместе с сервером пропадают его комнаты, сообщения,
/// приглашения, участники и роли. Поэтому сервер ищется по паре «идентификатор —
/// владелец», и любой другой пользователь получает тот же отказ «сервер не найден»,
/// что и для несуществующего сервера: чужие серверы нельзя даже обнаружить.
pub(crate) async fn delete(
    state: &AppState,
    access_token: &str,
    server_id: String,
) -> Result<(), ServerError> {
    let user_id = current_user_id(state, access_token).await?;
    let server_id = parse_server_id(server_id)?;
    owned_server(state, &server_id, &user_id).await?;
    let slot = state
        .server_quality_changes
        .try_reserve_user(server_id, user_id)?;
    let permit = super::support::reserve_membership(state, user_id)?;
    let bulk_job = state.layout_admission.try_reserve_bulk().map_err(|_| {
        ServerError::BadRequest(
            "Слишком много удалений серверов. Повтори попытку немного позже.".to_owned(),
        )
    })?;
    let state = state.clone();
    let access_token = access_token.to_owned();
    let (completed, result) = tokio::sync::oneshot::channel();
    // Резервации команды освобождаются до массового согласования; его лимит независим.
    tokio::spawn(async move {
        let _bulk_job = bulk_job;
        let outcome = delete_and_cleanup(&state, &access_token, server_id).await;
        drop(slot);
        drop(permit);
        match outcome {
            Ok((affected_users, cleanup)) => {
                let _ = completed.send(cleanup);
                crate::features::server_layout::reconcile_deleted_membership(
                    &state,
                    server_id,
                    affected_users,
                )
                .await;
            }
            Err(error) => {
                let _ = completed.send(Err(error));
            }
        }
    });
    result.await.map_err(anyhow::Error::from)?
}

async fn delete_and_cleanup(
    state: &AppState,
    access_token: &str,
    server_id: Uuid,
) -> Result<(Vec<Uuid>, Result<(), ServerError>), ServerError> {
    let quality = state.server_quality_changes.lock(server_id).await;
    let owner_user_id = current_user_id(state, access_token).await?;
    let Some(affected_users) = state
        .server_store
        .delete_owned_server(&server_id, &owner_user_id)
        .await
        .map_err(ServerError::Internal)?
    else {
        tracing::warn!(
            %server_id,
            user_id = %owner_user_id,
            "rejected server deletion for non-owner or missing server"
        );
        return Err(ServerError::NotFound(
            "Сервер не найден или недоступен.".to_owned(),
        ));
    };

    let cleanup = state
        .subscription_store
        .cleanup_deleted_server(&server_id)
        .await;
    drop(quality);
    crate::features::voice_chat::application::remove_deleted_server(state, server_id).await;
    let cleanup = cleanup.map_err(|error| {
        tracing::error!(%server_id, %error, "failed to clean subscriptions of deleted server");
        ServerError::Internal(error)
    });
    tracing::info!(
        %server_id,
        owner_user_id = %owner_user_id,
        "deleted server with its rooms, members and invites"
    );
    Ok((affected_users, cleanup))
}

/// Удаляет комнату с сервера, которым текущий пользователь управляет как владелец или по праву `ManageRooms`.
pub(crate) async fn delete_room(
    state: &AppState,
    access_token: &str,
    server_id: String,
    room_id: String,
) -> Result<(), ServerError> {
    let user_id = current_user_id(state, access_token).await?;
    let server_id = parse_server_id(server_id)?;
    let room_id = Uuid::parse_str(&room_id)
        .map_err(|_| ServerError::BadRequest("Комната не найдена.".to_owned()))?;
    let server = server_for_room_manager(state, &server_id, &user_id).await?;
    if state
        .server_store
        .find_server_room(&server.id, &room_id)
        .await
        .map_err(ServerError::Internal)?
        .is_none()
    {
        tracing::debug!(%server_id, %room_id, %user_id, "rejected missing room before deletion admission");
        return Err(ServerError::NotFound("Комната не найдена.".to_owned()));
    }
    let slot = state
        .server_quality_changes
        .try_reserve_user(server_id, user_id)?;
    let state = state.clone();
    let access_token = access_token.to_owned();
    tokio::spawn(async move {
        let _slot = slot;
        delete_room_and_cleanup(&state, &access_token, server_id, room_id).await
    })
    .await
    .map_err(anyhow::Error::from)?
}

async fn delete_room_and_cleanup(
    state: &AppState,
    access_token: &str,
    server_id: Uuid,
    room_id: Uuid,
) -> Result<(), ServerError> {
    let quality = state.server_quality_changes.lock(server_id).await;
    let user_id = current_user_id(state, access_token).await?;
    let server = server_for_room_manager(state, &server_id, &user_id).await?;
    let Some(room) = state
        .server_store
        .find_server_room(&server.id, &room_id)
        .await
        .map_err(ServerError::Internal)?
    else {
        return Err(ServerError::NotFound("Комната не найдена.".to_owned()));
    };
    let room_count = state
        .server_store
        .count_server_rooms(&server.id)
        .await
        .map_err(ServerError::Internal)?;

    if room_count <= 1 {
        return Err(ServerError::BadRequest(
            "Нельзя удалить последнюю комнату сервера.".to_owned(),
        ));
    }

    state
        .server_store
        .delete_server_room(&server.id, &room.id)
        .await
        .map_err(ServerError::Internal)?;
    drop(quality);
    crate::features::voice_chat::application::remove_deleted_room(state, server.id, room.id).await;

    tracing::info!(
        server_id = %server.id,
        room_id = %room.id,
        "deleted server room"
    );

    Ok(())
}
