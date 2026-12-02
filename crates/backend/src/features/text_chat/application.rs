//! Потоки приложения текстового чата.

use cheenhub_contracts::realtime::{
    DeleteMessage, DeleteMessageAccepted, LoadRoomHistory, MessageDeletedPayload, RealtimeKind,
    RealtimeModule, RoomHistory, SendMessage, SendMessageAccepted, TextChatKind, TextChatMessage,
};
use cheenhub_contracts::rest::AuthUser;
use cheenhub_contracts::rest::ServerRoomKind;
use chrono::Utc;
use tracing::error;
use uuid::Uuid;

use crate::features::images::application as image_application;
use crate::features::text_chat::domain::TextMessage;
use crate::features::text_chat::policy;
use crate::features::text_chat::validation;
use crate::state::AppState;

mod attachments;
mod author_roles;
mod edits;
mod history_authors;
mod message_summary;
mod pins;

use message_summary::{message_summary, reply_projections};

pub(crate) use attachments::{chat_image, upload_chat_image};
pub(crate) use author_roles::resolve_author_roles;
pub(crate) use edits::edit_message;
pub(crate) use pins::{list_pinned_messages, pin_message, unpin_message};

/// Загружает последние текстовые сообщения комнаты.
pub(crate) async fn load_room_history(
    state: &AppState,
    user_id: &Uuid,
    request: LoadRoomHistory,
) -> Result<RoomHistory, TextChatApplicationError> {
    let server_id = parse_id(&request.server_id, "Сервер не найден.")?;
    let room_id = parse_id(&request.room_id, "Комната не найдена.")?;
    let before_message_id = request
        .before_message_id
        .as_deref()
        .map(|value| parse_id(value, "История сообщений недоступна."))
        .transpose()?;
    ensure_room_text_available(state, user_id, &server_id, &room_id).await?;

    let page = state
        .text_chat_store
        .room_message_page(&room_id, before_message_id.as_ref())
        .await
        .map_err(|error| {
            if before_message_id.is_some() {
                TextChatApplicationError::BadRequest("История сообщений недоступна.".to_owned())
            } else {
                TextChatApplicationError::Internal(error)
            }
        })?;

    let mut avatar_urls = image_application::avatar_urls_by_user_ids(
        state,
        page.messages.iter().map(|message| message.author_user_id),
    )
    .await
    .map_err(TextChatApplicationError::Internal)?;

    if page
        .messages
        .iter()
        .any(|message| message.author_user_id == server_id)
    {
        match state
            .server_store
            .find_system_account_for_server(&server_id)
            .await
            .map_err(TextChatApplicationError::Internal)?
        {
            Some(account) => {
                if let Some(image_id) = account.avatar_image_id {
                    avatar_urls.insert(account.id, image_application::avatar_url(state, &image_id));
                }
            }
            None => {
                tracing::warn!(server_id = %server_id, "text history contains a system author without a system account")
            }
        }
    }

    let deleted_authors = history_authors::deleted_authors(state, &page.messages).await?;
    let author_ids = page
        .messages
        .iter()
        .filter(|message| !deleted_authors[&message.author_user_id])
        .map(|message| message.author_user_id)
        .collect::<Vec<_>>();
    let author_role_ids = if author_ids.is_empty() {
        std::collections::HashMap::new()
    } else {
        let server = state
            .server_store
            .find_server(&server_id)
            .await
            .map_err(TextChatApplicationError::Internal)?
            .ok_or_else(|| TextChatApplicationError::NotFound("Сервер не найден.".to_owned()))?;
        author_roles::author_role_ids(state, &server, &author_ids).await?
    };

    let replies = reply_projections(state, &page.messages).await?;
    Ok(RoomHistory {
        server_id: server_id.to_string(),
        room_id: room_id.to_string(),
        messages: page
            .messages
            .iter()
            .map(|message| {
                let mut summary = message_summary(
                    message,
                    avatar_urls.get(&message.author_user_id).cloned(),
                    &replies,
                );
                if deleted_authors[&message.author_user_id] {
                    summary.author_nickname = "Удалённый пользователь".to_owned();
                    summary.author_avatar_url = None;
                }
                summary
            })
            .collect(),
        has_more: page.has_more,
        author_role_ids,
    })
}

/// Сохраняет сообщение до рассылки и подтверждения отправки.
pub(crate) async fn send_message(
    state: &AppState,
    user: &AuthUser,
    user_id: &Uuid,
    request: SendMessage,
) -> Result<SendMessageAccepted, TextChatApplicationError> {
    let server_id = parse_id(&request.server_id, "Сервер не найден.")?;
    let room_id = parse_id(&request.room_id, "Комната не найдена.")?;
    ensure_room_write_allowed(state, user_id, &server_id, &room_id).await?;
    let attachments = load_message_attachments(
        state,
        user_id,
        &server_id,
        &room_id,
        &request.attachment_ids,
    )
    .await?;
    let body = if request.body.trim().is_empty() && !attachments.is_empty() {
        String::new()
    } else {
        validation::message_body(request.body)
            .map_err(|message| TextChatApplicationError::BadRequest(message.to_owned()))?
            .body
    };
    let reply_to_message_id = request
        .reply_to_message_id
        .as_deref()
        .map(|id| parse_id(id, "Исходное сообщение недоступно."))
        .transpose()?;
    let message = TextMessage {
        id: Uuid::new_v4(),
        server_id,
        room_id,
        author_user_id: *user_id,
        author_nickname: user.nickname.clone(),
        body,
        reply_to_message_id,
        attachments,
        created_at: Utc::now(),
        edited_at: None,
        deleted_at: None,
        deleted_by_user_id: None,
    };
    let inserted = state
        .text_chat_store
        .insert_text_message(message.clone())
        .await
        .map_err(TextChatApplicationError::Internal)?;
    if !inserted {
        tracing::warn!(%server_id, %room_id, %user_id, ?reply_to_message_id, "rejected text chat reply: original unavailable");
        return Err(TextChatApplicationError::BadRequest(
            "Исходное сообщение недоступно.".to_owned(),
        ));
    }
    let payload =
        message_summary::committed_message_summary(state, &message, user.avatar_url.clone()).await;
    tracing::debug!(message_id = %message.id, %room_id, ?reply_to_message_id, "persisted text chat message");

    if let Err(error) =
        fanout_room_message(state, payload.clone(), TextChatKind::MessageCreated).await
    {
        error!(
            message_id = %message.id,
            server_id = %message.server_id,
            room_id = %message.room_id,
            user_id = %message.author_user_id,
            %error,
            "failed to schedule text chat fanout"
        );
    }

    Ok(SendMessageAccepted { message: payload })
}

/// Мягко удаляет сообщение: автор всегда может удалить свое; модераторы с правом
/// `DeleteMessages` (или владелец сервера) могут удалить любое сообщение.
pub(crate) async fn delete_message(
    state: &AppState,
    user_id: &Uuid,
    request: DeleteMessage,
) -> Result<DeleteMessageAccepted, TextChatApplicationError> {
    let server_id = parse_id(&request.server_id, "Сервер не найден.")?;
    let room_id = parse_id(&request.room_id, "Комната не найдена.")?;
    let message_id = parse_id(&request.message_id, "Сообщение не найдено.")?;
    ensure_room_text_available(state, user_id, &server_id, &room_id).await?;

    let own_delete = state
        .text_chat_store
        .soft_delete_message(&server_id, &room_id, &message_id, user_id, true)
        .await
        .map_err(TextChatApplicationError::Internal)?;

    let message = if let Some(msg) = own_delete {
        msg
    } else {
        let can_moderate = policy::can_delete_any_message(state, user_id, &server_id)
            .await
            .map_err(TextChatApplicationError::Internal)?;
        if !can_moderate {
            return Err(TextChatApplicationError::NotFound(
                "Сообщение не найдено или уже удалено.".to_owned(),
            ));
        }
        state
            .text_chat_store
            .soft_delete_message(&server_id, &room_id, &message_id, user_id, false)
            .await
            .map_err(TextChatApplicationError::Internal)?
            .ok_or_else(|| {
                TextChatApplicationError::NotFound(
                    "Сообщение не найдено или уже удалено.".to_owned(),
                )
            })?
    };

    let deleted_payload = MessageDeletedPayload {
        server_id: message.server_id.to_string(),
        room_id: message.room_id.to_string(),
        message_id: message.id.to_string(),
    };

    if let Err(error) = fanout_message_deleted(state, deleted_payload).await {
        error!(
            message_id = %message.id,
            user_id = %user_id,
            %error,
            "failed to schedule text chat delete fanout"
        );
    }

    Ok(DeleteMessageAccepted {
        message_id: message.id.to_string(),
    })
}

/// Ошибка приложения текстового чата.
#[derive(Debug)]
pub(crate) enum TextChatApplicationError {
    /// Неверны форма запроса или цель.
    BadRequest(String),
    /// Пользователь не может получить доступ к запрошенному ресурсу чата.
    Unauthorized(String),
    /// Ресурс не найден.
    NotFound(String),
    /// В комнате запись разрешена только участникам с выбранными ролями.
    ReadOnlyRoom(String),
    /// Требуемая интеграция не настроена.
    Misconfigured {
        /// Имя интеграции или функции.
        feature: &'static str,
        /// Имена отсутствующих переменных окружения.
        missing: Vec<&'static str>,
        /// Сообщение для пользователя.
        message: String,
    },
    /// Неожиданная внутренняя ошибка.
    Internal(anyhow::Error),
}

pub(super) async fn ensure_room_text_available(
    state: &AppState,
    user_id: &Uuid,
    server_id: &Uuid,
    room_id: &Uuid,
) -> Result<(), TextChatApplicationError> {
    let Some(room) = state
        .server_store
        .find_server_room(server_id, room_id)
        .await
        .map_err(TextChatApplicationError::Internal)?
    else {
        return Err(TextChatApplicationError::NotFound(
            "Комната не найдена.".to_owned(),
        ));
    };
    if room.kind == ServerRoomKind::Voice {
        return Err(TextChatApplicationError::BadRequest(
            "В этой комнате нет текстового чата.".to_owned(),
        ));
    }
    if policy::can_receive_room_event(state, user_id, server_id, room_id)
        .await
        .map_err(TextChatApplicationError::Internal)?
    {
        Ok(())
    } else {
        Err(TextChatApplicationError::Unauthorized(
            "Нет доступа к этой комнате.".to_owned(),
        ))
    }
}

/// Проверяет, что комната доступна для чтения и что пользователю разрешено в неё писать.
pub(super) async fn ensure_room_write_allowed(
    state: &AppState,
    user_id: &Uuid,
    server_id: &Uuid,
    room_id: &Uuid,
) -> Result<(), TextChatApplicationError> {
    ensure_room_text_available(state, user_id, server_id, room_id).await?;
    if policy::can_write_to_room(state, user_id, server_id, room_id)
        .await
        .map_err(TextChatApplicationError::Internal)?
    {
        return Ok(());
    }

    tracing::warn!(
        server_id = %server_id,
        room_id = %room_id,
        user_id = %user_id,
        "rejected text chat write in read-only room"
    );

    Err(TextChatApplicationError::ReadOnlyRoom(
        "В этой комнате писать могут только участники с выбранными ролями.".to_owned(),
    ))
}

async fn fanout_room_message(
    state: &AppState,
    message: TextChatMessage,
    kind: TextChatKind,
) -> anyhow::Result<()> {
    let server_id = Uuid::parse_str(&message.server_id)?;
    let room_id = Uuid::parse_str(&message.room_id)?;
    let candidates = crate::features::servers::realtime::server_recipients(
        state,
        RealtimeModule::TextChat,
        &server_id,
    )
    .await;
    let mut stream_ids = Vec::new();

    for candidate in candidates {
        match policy::can_receive_room_event(state, &candidate.user_id, &server_id, &room_id).await
        {
            Ok(true) => stream_ids.push(candidate.stream_id),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(
                    stream_id = %candidate.stream_id,
                    user_id = %candidate.user_id,
                    %error,
                    ?kind,
                    "failed to evaluate text chat fanout policy"
                );
            }
        }
    }

    state
        .realtime_hub
        .fanout_to_streams(
            RealtimeModule::TextChat,
            &server_id,
            RealtimeKind::TextChat(kind),
            &stream_ids,
            message,
        )
        .await;

    Ok(())
}

async fn fanout_message_deleted(
    state: &AppState,
    message: MessageDeletedPayload,
) -> anyhow::Result<()> {
    let server_id = Uuid::parse_str(&message.server_id)?;
    let room_id = Uuid::parse_str(&message.room_id)?;
    let candidates = crate::features::servers::realtime::server_recipients(
        state,
        RealtimeModule::TextChat,
        &server_id,
    )
    .await;
    let mut stream_ids = Vec::new();

    for candidate in candidates {
        match policy::can_receive_room_event(state, &candidate.user_id, &server_id, &room_id).await
        {
            Ok(true) => stream_ids.push(candidate.stream_id),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(
                    stream_id = %candidate.stream_id,
                    user_id = %candidate.user_id,
                    %error,
                    "failed to evaluate text chat delete fanout policy"
                );
            }
        }
    }

    state
        .realtime_hub
        .fanout_to_streams(
            RealtimeModule::TextChat,
            &server_id,
            RealtimeKind::TextChat(TextChatKind::MessageDeleted),
            &stream_ids,
            message,
        )
        .await;

    Ok(())
}

pub(super) fn parse_id(value: &str, message: &str) -> Result<Uuid, TextChatApplicationError> {
    Uuid::parse_str(value).map_err(|_| TextChatApplicationError::BadRequest(message.to_owned()))
}

async fn load_message_attachments(
    state: &AppState,
    user_id: &Uuid,
    server_id: &Uuid,
    room_id: &Uuid,
    attachment_ids: &[String],
) -> Result<Vec<crate::features::text_chat::domain::ChatAttachment>, TextChatApplicationError> {
    if attachment_ids.len() > 1 {
        return Err(TextChatApplicationError::BadRequest(
            "К сообщению можно прикрепить только одно изображение.".to_owned(),
        ));
    }

    let mut attachments = Vec::new();
    for attachment_id in attachment_ids {
        let attachment_id = parse_id(attachment_id, "Изображение не найдено.")?;
        let attachment = state
            .text_chat_store
            .find_chat_attachment(&attachment_id)
            .await
            .map_err(TextChatApplicationError::Internal)?
            .ok_or_else(|| {
                TextChatApplicationError::BadRequest("Изображение не найдено.".to_owned())
            })?;
        if attachment.server_id != *server_id
            || attachment.room_id != *room_id
            || attachment.uploader_user_id != *user_id
            || attachment.message_id.is_some()
        {
            return Err(TextChatApplicationError::BadRequest(
                "Изображение недоступно для этого сообщения.".to_owned(),
            ));
        }
        attachments.push(attachment);
    }

    Ok(attachments)
}

#[cfg(test)]
mod tests;
