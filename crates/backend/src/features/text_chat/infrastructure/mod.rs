//! Инфраструктурный слой текстового чата.

mod entities;
mod in_memory;
mod object_storage;
mod postgres;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::features::text_chat::domain::{
    ChatAttachment, MessagesPerMinute, NewChatAttachment, PinnedMessage, TextMessage,
};

#[cfg(test)]
mod tests;

pub(crate) use in_memory::InMemoryTextChatStore;
#[cfg(test)]
pub(crate) use object_storage::InMemoryChatAttachmentObjectStore;
pub(crate) use object_storage::{
    ChatAttachmentObjectStore, DisabledChatAttachmentObjectStore, S3ChatAttachmentObjectStore,
};
pub(crate) use postgres::PostgresTextChatStore;

const HISTORY_LIMIT: u64 = 50;
/// Максимальное число закреплений в одной комнате.
pub(crate) const PIN_LIMIT: usize = 50;

/// Результат атомарной попытки закрепления сообщения.
pub(crate) enum PinMessageResult {
    /// Закрепление создано и сохранено.
    Pinned(Box<PinnedMessage>),
    /// Сообщение уже закреплено.
    AlreadyPinned,
    /// Достигнут лимит закреплений комнаты.
    LimitReached,
    /// Сообщение отсутствует, удалено или находится в другой комнате.
    NotFound,
}

/// Одна страница текстовых сообщений.
pub(crate) struct TextMessagePage {
    /// Сообщения в порядке от старых к новым.
    pub(crate) messages: Vec<TextMessage>,
    /// Доступны ли более старые сообщения перед этой страницей.
    pub(crate) has_more: bool,
}

/// Граница хранилища текстового чата.
#[async_trait]
pub(crate) trait TextChatStore: Send + Sync {
    /// Атомарно вставляет сообщение, проверяя доступность оригинала в той же комнате.
    ///
    /// Возвращает false, если указанный оригинал отсутствует или удалён.
    async fn insert_text_message(&self, message: TextMessage) -> anyhow::Result<bool>;

    /// Загружает неудалённые оригиналы ответов в пределах одного сервера и комнаты.
    async fn reply_originals(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_ids: &[Uuid],
    ) -> anyhow::Result<Vec<TextMessage>>;

    /// Вставляет метаданные вложения чата.
    async fn insert_chat_attachment(&self, attachment: NewChatAttachment) -> anyhow::Result<()>;

    /// Находит метаданные вложения чата по идентификатору.
    async fn find_chat_attachment(
        &self,
        attachment_id: &Uuid,
    ) -> anyhow::Result<Option<ChatAttachment>>;

    /// Загружает одну страницу сообщений комнаты в порядке от старых к новым.
    async fn room_message_page(
        &self,
        room_id: &Uuid,
        before_message_id: Option<&Uuid>,
    ) -> anyhow::Result<TextMessagePage>;

    /// Находит неудалённое сообщение указанного автора и комнаты вместе с вложениями.
    async fn find_editable_text_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
        author_user_id: &Uuid,
    ) -> anyhow::Result<Option<TextMessage>>;

    /// Атомарно изменяет только текст собственного неудалённого сообщения.
    ///
    /// Возвращает None, если автор, комната или состояние сообщения не совпадают.
    async fn edit_text_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
        author_user_id: &Uuid,
        body: String,
    ) -> anyhow::Result<Option<TextMessage>>;

    /// Мягко удаляет сообщение, фиксируя, кто его удалил.
    ///
    /// Удаление всегда ограничено сообщением, которое реально принадлежит
    /// паре `server_id`/`room_id`. Это не позволяет использовать проверку прав,
    /// выполненную для запрошенной комнаты, чтобы удалить сообщение из чужой
    /// комнаты или сервера (IDOR между арендаторами).
    ///
    /// Когда `require_authorship` равно `true`, удаление отклоняется, если только
    /// `deleted_by_user_id` не совпадает с автором сообщения (удаление своего сообщения).
    /// Когда `false`, удаляется любое не удаленное сообщение независимо от автора
    /// (удаление модератором).
    ///
    /// Возвращает `Some(updated_message)` при успехе, `None`, когда сообщение
    /// не существует, уже удалено, не принадлежит указанной комнате или
    /// проверка авторства не прошла.
    async fn soft_delete_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
        deleted_by_user_id: &Uuid,
        require_authorship: bool,
    ) -> anyhow::Result<Option<TextMessage>>;

    /// Атомарно закрепляет существующее неудалённое сообщение с лимитом на комнату.
    async fn pin_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
        user_id: &Uuid,
    ) -> anyhow::Result<PinMessageResult>;

    /// Снимает закрепление, не удаляя само сообщение.
    ///
    /// Возвращает `false`, если закрепления в указанной комнате уже нет.
    async fn unpin_message(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        message_id: &Uuid,
    ) -> anyhow::Result<bool>;

    /// Возвращает до PIN_LIMIT закреплений комнаты, начиная с самых новых.
    async fn list_pinned_messages(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
    ) -> anyhow::Result<Vec<PinnedMessage>>;

    /// Считает все текстовые сообщения комнат, включая мягко удалённые.
    async fn count_text_messages(&self) -> anyhow::Result<u64>;

    /// Возвращает число сообщений по минутам в полуинтервале `(since, until]`.
    ///
    /// Минуты без сообщений в ответе отсутствуют, поэтому вызывающий код
    /// достраивает временную шкалу сам. Границы задаются в UTC.
    async fn count_messages_per_minute(
        &self,
        since: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> anyhow::Result<Vec<MessagesPerMinute>>;
}
