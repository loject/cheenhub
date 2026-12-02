//! Простое in-memory-хранилище текстового чата.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::anyhow;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::features::text_chat::domain::{
    ChatAttachment, MessagesPerMinute, NewChatAttachment, PinnedMessage, TextMessage,
};
use crate::features::text_chat::infrastructure::{
    HISTORY_LIMIT, PIN_LIMIT, PinMessageResult, TextChatStore, TextMessagePage,
};

/// In-memory-хранилище текстового чата для локального запуска и тестов.
#[derive(Default)]
pub(crate) struct InMemoryTextChatStore {
    messages: Mutex<Vec<TextMessage>>,
    attachments: Mutex<Vec<ChatAttachment>>,
    pins: Mutex<Vec<PinnedMessage>>,
    #[cfg(test)]
    fail_reply_read: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
impl InMemoryTextChatStore {
    /// Имитирует сбой чтения оригиналов независимо от успешного сохранения сообщений.
    pub(in crate::features::text_chat) fn set_reply_read_failure(&self, fail: bool) {
        self.fail_reply_read
            .store(fail, std::sync::atomic::Ordering::Relaxed);
    }
}

#[async_trait]
impl TextChatStore for InMemoryTextChatStore {
    async fn insert_text_message(&self, message: TextMessage) -> anyhow::Result<bool> {
        let mut messages = self.messages.lock().map_err(|_| poisoned())?;
        if let Some(original_id) = message.reply_to_message_id
            && !messages.iter().any(|original| {
                original.id == original_id
                    && original.server_id == message.server_id
                    && original.room_id == message.room_id
                    && original.deleted_at.is_none()
            })
        {
            return Ok(false);
        }
        let attachment_ids = message
            .attachments
            .iter()
            .map(|attachment| attachment.id)
            .collect::<Vec<_>>();
        {
            let mut attachments = self.attachments.lock().map_err(|_| poisoned())?;
            for attachment in attachments
                .iter_mut()
                .filter(|attachment| attachment_ids.contains(&attachment.id))
            {
                attachment.message_id = Some(message.id);
            }
        }
        messages.push(message);
        Ok(true)
    }

    async fn reply_originals(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_ids: &[Uuid],
    ) -> anyhow::Result<Vec<TextMessage>> {
        #[cfg(test)]
        if self
            .fail_reply_read
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(anyhow!("injected reply projection failure"));
        }
        Ok(self
            .messages
            .lock()
            .map_err(|_| poisoned())?
            .iter()
            .filter(|message| {
                message.server_id == *server_id
                    && message.room_id == *room_id
                    && message.deleted_at.is_none()
                    && message_ids.contains(&message.id)
            })
            .cloned()
            .collect())
    }

    async fn insert_chat_attachment(&self, attachment: NewChatAttachment) -> anyhow::Result<()> {
        self.attachments
            .lock()
            .map_err(|_| poisoned())?
            .push(ChatAttachment {
                id: attachment.id,
                server_id: attachment.server_id,
                room_id: attachment.room_id,
                uploader_user_id: attachment.uploader_user_id,
                message_id: attachment.message_id,
                bucket: attachment.bucket,
                object_key: attachment.object_key,
                content_type: attachment.content_type,
                byte_size: attachment.byte_size,
                width: attachment.width,
                height: attachment.height,
                sha256: attachment.sha256,
                original_filename: attachment.original_filename,
                created_at: Utc::now(),
            });

        Ok(())
    }

    async fn find_chat_attachment(
        &self,
        attachment_id: &Uuid,
    ) -> anyhow::Result<Option<ChatAttachment>> {
        Ok(self
            .attachments
            .lock()
            .map_err(|_| poisoned())?
            .iter()
            .find(|attachment| attachment.id == *attachment_id)
            .cloned())
    }

    async fn room_message_page(
        &self,
        room_id: &Uuid,
        before_message_id: Option<&Uuid>,
    ) -> anyhow::Result<TextMessagePage> {
        let mut messages = self
            .messages
            .lock()
            .map_err(|_| poisoned())?
            .iter()
            .filter(|message| message.room_id == *room_id && message.deleted_at.is_none())
            .cloned()
            .collect::<Vec<_>>();
        let attachments = self.attachments.lock().map_err(|_| poisoned())?.clone();
        for message in &mut messages {
            message.attachments = attachments
                .iter()
                .filter(|attachment| attachment.message_id == Some(message.id))
                .cloned()
                .collect();
        }
        messages.sort_by_key(|message| (message.created_at, message.id));
        if let Some(before_message_id) = before_message_id {
            let Some(cursor_index) = messages
                .iter()
                .position(|message| message.id == *before_message_id)
            else {
                return Err(anyhow!("message history cursor was not found"));
            };
            messages.truncate(cursor_index);
        }
        let start = messages
            .len()
            .saturating_sub(usize::try_from(HISTORY_LIMIT).unwrap_or(50));
        let has_more = start > 0;

        Ok(TextMessagePage {
            messages: messages.split_off(start),
            has_more,
        })
    }

    async fn find_editable_text_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
        author_user_id: &Uuid,
    ) -> anyhow::Result<Option<TextMessage>> {
        let message = self
            .messages
            .lock()
            .map_err(|_| poisoned())?
            .iter()
            .find(|message| {
                message.server_id == *server_id
                    && message.room_id == *room_id
                    && message.id == *message_id
                    && message.author_user_id == *author_user_id
                    && message.deleted_at.is_none()
            })
            .cloned();
        Ok(message)
    }

    async fn edit_text_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
        author_user_id: &Uuid,
        body: String,
    ) -> anyhow::Result<Option<TextMessage>> {
        let mut messages = self.messages.lock().map_err(|_| poisoned())?;
        let Some(message) = messages.iter_mut().find(|message| {
            message.server_id == *server_id
                && message.room_id == *room_id
                && message.id == *message_id
                && message.author_user_id == *author_user_id
                && message.deleted_at.is_none()
        }) else {
            return Ok(None);
        };
        message.body = body;
        message.edited_at = Some(Utc::now());
        Ok(Some(message.clone()))
    }

    async fn soft_delete_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
        deleted_by_user_id: &Uuid,
        require_authorship: bool,
    ) -> anyhow::Result<Option<TextMessage>> {
        let mut messages = self.messages.lock().map_err(|_| poisoned())?;
        let Some(message) = messages.iter_mut().find(|m| {
            m.id == *message_id
                && m.server_id == *server_id
                && m.room_id == *room_id
                && m.deleted_at.is_none()
                && (!require_authorship || m.author_user_id == *deleted_by_user_id)
        }) else {
            return Ok(None);
        };
        message.deleted_at = Some(Utc::now());
        message.deleted_by_user_id = Some(*deleted_by_user_id);
        self.pins
            .lock()
            .map_err(|_| poisoned())?
            .retain(|pin| pin.message.id != *message_id);

        Ok(Some(message.clone()))
    }

    async fn pin_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
        user_id: &Uuid,
    ) -> anyhow::Result<PinMessageResult> {
        let messages = self.messages.lock().map_err(|_| poisoned())?;
        let Some(message) = messages
            .iter()
            .find(|message| {
                message.id == *message_id
                    && message.server_id == *server_id
                    && message.room_id == *room_id
                    && message.deleted_at.is_none()
            })
            .cloned()
        else {
            return Ok(PinMessageResult::NotFound);
        };
        let mut pins = self.pins.lock().map_err(|_| poisoned())?;
        if pins.iter().any(|pin| pin.message.id == *message_id) {
            return Ok(PinMessageResult::AlreadyPinned);
        }
        if pins
            .iter()
            .filter(|pin| pin.message.room_id == *room_id)
            .count()
            >= PIN_LIMIT
        {
            return Ok(PinMessageResult::LimitReached);
        }
        let pin = PinnedMessage {
            message,
            pinned_by_user_id: *user_id,
            pinned_at: Utc::now(),
        };
        pins.push(pin.clone());
        tracing::debug!(%server_id, %room_id, %message_id, %user_id, "stored in-memory message pin");
        Ok(PinMessageResult::Pinned(Box::new(pin)))
    }

    async fn unpin_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
    ) -> anyhow::Result<bool> {
        let mut pins = self.pins.lock().map_err(|_| poisoned())?;
        let previous = pins.len();
        pins.retain(|pin| {
            pin.message.id != *message_id
                || pin.message.server_id != *server_id
                || pin.message.room_id != *room_id
        });
        if previous != pins.len() {
            tracing::debug!(%server_id, %room_id, %message_id, "removed in-memory message pin");
        }
        Ok(previous != pins.len())
    }

    async fn list_pinned_messages(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
    ) -> anyhow::Result<Vec<PinnedMessage>> {
        let pins = self.pins.lock().map_err(|_| poisoned())?;
        let mut selected = pins
            .iter()
            .filter(|pin| pin.message.server_id == *server_id && pin.message.room_id == *room_id)
            .cloned()
            .collect::<Vec<_>>();
        selected.sort_by_key(|pin| {
            (
                std::cmp::Reverse(pin.pinned_at),
                std::cmp::Reverse(pin.message.id),
            )
        });
        Ok(selected)
    }

    async fn count_text_messages(&self) -> anyhow::Result<u64> {
        let messages = self.messages.lock().map_err(|_| poisoned())?;
        Ok(messages.len() as u64)
    }

    async fn count_messages_per_minute(
        &self,
        since: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> anyhow::Result<Vec<MessagesPerMinute>> {
        let messages = self.messages.lock().map_err(|_| poisoned())?;
        let mut per_minute: BTreeMap<i64, u64> = Default::default();

        // Полуинтервал (since, until] совпадает с запросом истории сообщений,
        // поэтому счётчик и график показывают одно и то же окно.
        for message in messages
            .iter()
            .filter(|message| message.created_at > since && message.created_at <= until)
        {
            *per_minute
                .entry(message.created_at.timestamp() - message.created_at.timestamp() % 60)
                .or_default() += 1;
        }

        Ok(per_minute
            .into_iter()
            .map(|(minute, messages)| MessagesPerMinute {
                minute: DateTime::from_timestamp(minute, 0).unwrap_or(since),
                messages,
            })
            .collect())
    }
}

fn poisoned() -> anyhow::Error {
    anyhow!("in-memory text chat store lock poisoned")
}
