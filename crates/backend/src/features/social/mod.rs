//! Функция друзей и личных сообщений.

mod application;
mod domain;
mod error;
pub(crate) mod infrastructure;
pub(crate) mod presence;
pub(crate) mod realtime;
mod support;
mod transport;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{delete, get, patch, post},
};

use crate::state::AppState;

pub(crate) use application::{CallHistoryRecord, record_call_event};
pub(crate) use application::{
    DirectMessageVoiceAccess, direct_message_voice_access, direct_message_voice_accesses_for_user,
    direct_message_voice_user_ids,
};
pub(crate) use application::{
    ensure_incoming_call_allowed, ensure_incoming_dm_allowed, ensure_incoming_room_invite_allowed,
    ensure_not_blocked,
};
pub(crate) use error::SocialError;

#[cfg(test)]
pub(crate) use application::{
    accept_friend_request, open_dm_conversation, send_dm_message, send_friend_request,
    update_privacy_settings,
};

/// Собирает маршруты друзей.
pub(crate) fn friend_routes() -> Router<AppState> {
    Router::new()
        .route("/search", get(transport::search_users))
        .route("/", get(transport::list_friends))
        .route("/requests/incoming", get(transport::list_incoming_requests))
        .route("/requests/outgoing", get(transport::list_outgoing_requests))
        .route("/requests", post(transport::send_friend_request))
        .route(
            "/requests/{request_id}/accept",
            post(transport::accept_friend_request),
        )
        .route(
            "/requests/{request_id}/decline",
            post(transport::decline_friend_request),
        )
        .route(
            "/requests/{request_id}/cancel",
            post(transport::cancel_friend_request),
        )
        .route("/{friend_user_id}", delete(transport::delete_friend))
}

/// Собирает маршруты настроек приватности и блокировок.
pub(crate) fn privacy_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/settings",
            get(transport::get_privacy_settings).put(transport::update_privacy_settings),
        )
        .route("/blocks", get(transport::list_blocked_users))
        .route(
            "/blocks/{user_id}",
            axum::routing::put(transport::block_user).delete(transport::unblock_user),
        )
}

/// Собирает маршруты личных сообщений.
pub(crate) fn dm_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/conversations",
            get(transport::list_dm_conversations).post(transport::open_dm_conversation),
        )
        .route(
            "/conversations/{conversation_id}/messages",
            get(transport::list_dm_messages).post(transport::send_dm_message),
        )
        .route(
            "/conversations/{conversation_id}/messages/{message_id}",
            patch(transport::edit_dm_message),
        )
        .route(
            "/conversations/{conversation_id}/images",
            post(transport::upload_dm_image).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/conversations/{conversation_id}/images/{image_id}",
            get(transport::dm_image),
        )
        .route(
            "/conversations/{conversation_id}/read",
            post(transport::mark_dm_conversation_read),
        )
}
