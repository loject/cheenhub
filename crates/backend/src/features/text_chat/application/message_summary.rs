//! Преобразование сохранённых сообщений и оригиналов ответов в realtime-контракты.

use cheenhub_contracts::realtime::{TextChatImageAttachment, TextChatMessage, TextChatReply};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use super::{TextChatApplicationError, history_authors};
use crate::features::text_chat::domain::TextMessage;
use crate::state::AppState;

/// Создаёт публичный снимок сообщения с переданными представлениями оригиналов.
pub(super) fn message_summary(
    message: &TextMessage,
    author_avatar_url: Option<String>,
    replies: &HashMap<Uuid, TextChatReply>,
) -> TextChatMessage {
    TextChatMessage {
        id: message.id.to_string(),
        server_id: message.server_id.to_string(),
        room_id: message.room_id.to_string(),
        author_user_id: message.author_user_id.to_string(),
        author_nickname: message.author_nickname.clone(),
        author_avatar_url,
        body: message.body.clone(),
        attachments: message
            .attachments
            .iter()
            .map(|attachment| TextChatImageAttachment {
                id: attachment.id.to_string(),
                content_type: attachment.content_type.clone(),
                byte_size: attachment.byte_size,
                width: attachment.width,
                height: attachment.height,
            })
            .collect(),
        delivery_status: None,
        reply: message.reply_to_message_id.map(|id| {
            replies
                .get(&id)
                .cloned()
                .unwrap_or_else(|| empty_reply(id, false))
        }),
        created_at: message.created_at.to_rfc3339(),
        edited_at: message.edited_at.as_ref().map(|value| value.to_rfc3339()),
    }
}

fn empty_reply(id: Uuid, unavailable: bool) -> TextChatReply {
    TextChatReply {
        message_id: id.to_string(),
        author_nickname: None,
        body: None,
        edited_at: None,
        unavailable,
    }
}

/// Загружает актуальные цитаты одной комнаты пакетным запросом.
pub(super) async fn reply_projections(
    state: &AppState,
    messages: &[TextMessage],
) -> Result<HashMap<Uuid, TextChatReply>, TextChatApplicationError> {
    let Some(first) = messages.first() else {
        return Ok(HashMap::new());
    };
    let ids = messages
        .iter()
        .filter_map(|m| m.reply_to_message_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let originals = state
        .text_chat_store
        .reply_originals(&first.server_id, &first.room_id, &ids)
        .await
        .map_err(TextChatApplicationError::Internal)?;
    let deleted_authors = history_authors::deleted_authors(state, &originals).await?;
    Ok(originals
        .into_iter()
        .map(|original| {
            let nickname = if deleted_authors[&original.author_user_id] {
                "Удалённый пользователь".to_owned()
            } else {
                original.author_nickname
            };
            (
                original.id,
                TextChatReply {
                    message_id: original.id.to_string(),
                    author_nickname: Some(nickname),
                    body: Some(original.body.chars().take(512).collect()),
                    edited_at: original.edited_at.map(|value| value.to_rfc3339()),
                    unavailable: false,
                },
            )
        })
        .collect())
}

/// Формирует снимок уже сохранённого сообщения без превращения ошибки projection в отказ записи.
/// При ошибке чтения передаёт ссылку без текста с признаком временной недоступности.
pub(super) async fn committed_message_summary(
    state: &AppState,
    message: &TextMessage,
    avatar_url: Option<String>,
) -> TextChatMessage {
    let replies = committed_reply_projections(state, message).await;
    message_summary(message, avatar_url, &replies)
}

/// Загружает цитату после подтверждённой записи, сохраняя успешный результат операции при сбое чтения.
pub(super) async fn committed_reply_projections(
    state: &AppState,
    message: &TextMessage,
) -> HashMap<Uuid, TextChatReply> {
    match reply_projections(state, std::slice::from_ref(message)).await {
        Ok(replies) => replies,
        Err(error) => {
            tracing::warn!(message_id = %message.id, room_id = %message.room_id, ?error, "failed to resolve reply after message commit");
            message
                .reply_to_message_id
                .into_iter()
                .map(|id| (id, empty_reply(id, true)))
                .collect()
        }
    }
}
