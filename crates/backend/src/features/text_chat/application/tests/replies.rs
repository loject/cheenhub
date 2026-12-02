use cheenhub_contracts::realtime::{DeleteMessage, EditMessage, LoadRoomHistory, SendMessage};
use cheenhub_contracts::rest::ServerRoomKind;
use uuid::Uuid;

use super::super::{
    TextChatApplicationError, delete_message, edit_message, load_room_history, send_message,
};
use super::{create_server_room, registered_user, state};

#[tokio::test]
async fn reply_projection_tracks_original_and_preserves_body_limit() {
    let state = state();
    let auth = registered_user(&state, "reply_owner", "reply-owner@example.com").await;
    let user_id = Uuid::parse_str(&auth.user.id).unwrap();
    let (server_id, room_id) = create_server_room(
        &state,
        &user_id,
        "Replies",
        "general",
        ServerRoomKind::TextAndVoice,
    )
    .await;
    let request = |body: String, reply_to_message_id: Option<String>| SendMessage {
        server_id: server_id.clone(),
        room_id: room_id.clone(),
        body,
        attachment_ids: vec![],
        reply_to_message_id,
    };
    let original = send_message(
        &state,
        &auth.user,
        &user_id,
        request("Оригинал".to_owned(), None),
    )
    .await
    .unwrap()
    .message;
    assert!(original.reply.is_none());
    let accepted = send_message(
        &state,
        &auth.user,
        &user_id,
        request("🙂".repeat(2000), Some(original.id.clone())),
    )
    .await
    .unwrap()
    .message;
    let projection = accepted.reply.as_ref().unwrap();
    assert_eq!(projection.message_id, original.id);
    assert_eq!(
        projection.author_nickname.as_deref(),
        Some(auth.user.nickname.as_str())
    );
    assert_eq!(projection.body.as_deref(), Some("Оригинал"));
    assert_eq!(accepted.body.chars().count(), 2000);
    let oversized = send_message(
        &state,
        &auth.user,
        &user_id,
        request("🙂".repeat(2001), Some(original.id.clone())),
    )
    .await;
    assert!(matches!(
        oversized,
        Err(TextChatApplicationError::BadRequest(_))
    ));
    let history_request = || LoadRoomHistory {
        server_id: server_id.clone(),
        room_id: room_id.clone(),
        before_message_id: None,
    };
    let history = load_room_history(&state, &user_id, history_request())
        .await
        .unwrap();
    assert_eq!(
        history
            .messages
            .iter()
            .find(|m| m.id == accepted.id)
            .unwrap()
            .reply,
        accepted.reply
    );
    edit_message(
        &state,
        &auth.user,
        &user_id,
        EditMessage {
            server_id: server_id.clone(),
            room_id: room_id.clone(),
            message_id: original.id.clone(),
            body: "Исправлено".to_owned(),
        },
    )
    .await
    .unwrap();
    let history = load_room_history(&state, &user_id, history_request())
        .await
        .unwrap();
    assert_eq!(
        history
            .messages
            .iter()
            .find(|m| m.id == accepted.id)
            .unwrap()
            .reply
            .as_ref()
            .unwrap()
            .body
            .as_deref(),
        Some("Исправлено")
    );
    delete_message(
        &state,
        &user_id,
        DeleteMessage {
            server_id: server_id.clone(),
            room_id: room_id.clone(),
            message_id: original.id.clone(),
        },
    )
    .await
    .unwrap();
    let history = load_room_history(&state, &user_id, history_request())
        .await
        .unwrap();
    assert_eq!(history.messages.len(), 1);
    let projection = history.messages[0].reply.as_ref().unwrap();
    assert_eq!(projection.message_id, original.id);
    assert!(projection.body.is_none());
    assert!(projection.author_nickname.is_none());
    assert!(
        send_message(
            &state,
            &auth.user,
            &user_id,
            request("Поздний ответ".to_owned(), Some(original.id))
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn reply_rejects_missing_invalid_and_foreign_originals() {
    let state = state();
    let auth = registered_user(&state, "reply_scope", "reply-scope@example.com").await;
    let user_id = Uuid::parse_str(&auth.user.id).unwrap();
    let (server_id, room_id) = create_server_room(
        &state,
        &user_id,
        "Replies",
        "general",
        ServerRoomKind::TextAndVoice,
    )
    .await;
    let other_room = state
        .server_store
        .insert_server_room(
            &Uuid::parse_str(&server_id).unwrap(),
            "other".to_owned(),
            ServerRoomKind::TextAndVoice,
            crate::features::servers::domain::ServerRoomWriteAccess::all_members(),
        )
        .await
        .unwrap();
    let (other_server_id, other_room_id) = create_server_room(
        &state,
        &user_id,
        "Other server",
        "general",
        ServerRoomKind::TextAndVoice,
    )
    .await;
    let mut invalid_ids = vec!["invalid".to_owned(), Uuid::new_v4().to_string()];
    for (server, room) in [
        (server_id.clone(), other_room.id.to_string()),
        (other_server_id, other_room_id),
    ] {
        let foreign = send_message(
            &state,
            &auth.user,
            &user_id,
            SendMessage {
                server_id: server,
                room_id: room,
                body: "Чужая комната".to_owned(),
                attachment_ids: vec![],
                reply_to_message_id: None,
            },
        )
        .await
        .unwrap();
        invalid_ids.push(foreign.message.id);
    }
    for id in invalid_ids {
        let result = send_message(
            &state,
            &auth.user,
            &user_id,
            SendMessage {
                server_id: server_id.clone(),
                room_id: room_id.clone(),
                body: "Ответ".to_owned(),
                attachment_ids: vec![],
                reply_to_message_id: Some(id),
            },
        )
        .await;
        assert!(matches!(
            result,
            Err(TextChatApplicationError::BadRequest(_))
        ));
    }
    let history = load_room_history(
        &state,
        &user_id,
        LoadRoomHistory {
            server_id,
            room_id,
            before_message_id: None,
        },
    )
    .await
    .unwrap();
    assert!(history.messages.is_empty());
}

#[tokio::test]
async fn committed_reply_send_and_edit_succeed_when_projection_read_fails() {
    let mut state = state();
    let store = std::sync::Arc::new(
        crate::features::text_chat::infrastructure::InMemoryTextChatStore::default(),
    );
    state.text_chat_store = store.clone();
    let auth = registered_user(&state, "reply_failure", "reply-failure@example.com").await;
    let user_id = Uuid::parse_str(&auth.user.id).unwrap();
    let (server_id, room_id) = create_server_room(
        &state,
        &user_id,
        "Replies",
        "general",
        ServerRoomKind::TextAndVoice,
    )
    .await;
    let request = |body: &str, reply_to_message_id: Option<String>| SendMessage {
        server_id: server_id.clone(),
        room_id: room_id.clone(),
        body: body.to_owned(),
        attachment_ids: vec![],
        reply_to_message_id,
    };
    let original = send_message(&state, &auth.user, &user_id, request("Оригинал", None))
        .await
        .unwrap()
        .message;

    store.set_reply_read_failure(true);
    let accepted = send_message(
        &state,
        &auth.user,
        &user_id,
        request("Ответ", Some(original.id.clone())),
    )
    .await
    .unwrap()
    .message;
    let projection = accepted.reply.as_ref().unwrap();
    assert_eq!(projection.message_id, original.id);
    assert!(projection.unavailable);
    assert!(projection.body.is_none());
    let edited = edit_message(
        &state,
        &auth.user,
        &user_id,
        EditMessage {
            server_id: server_id.clone(),
            room_id: room_id.clone(),
            message_id: accepted.id.clone(),
            body: "Исправленный ответ".into(),
        },
    )
    .await
    .unwrap()
    .message;
    assert!(edited.reply.as_ref().unwrap().unavailable);

    store.set_reply_read_failure(false);
    let history = load_room_history(
        &state,
        &user_id,
        LoadRoomHistory {
            server_id,
            room_id,
            before_message_id: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(history.messages.len(), 2);
    let saved = history
        .messages
        .iter()
        .find(|message| message.id == accepted.id)
        .unwrap();
    assert_eq!(saved.body, "Исправленный ответ");
    let projection = saved.reply.as_ref().unwrap();
    assert!(!projection.unavailable);
    assert_eq!(projection.body.as_deref(), Some("Оригинал"));
}
