//! Вставка сообщений локального social-хранилища с учётом системных событий.

use super::in_memory::{InMemorySocialStore, poisoned};
use crate::features::social::domain::DmMessage;

/// Сохраняет сообщение атомарно относительно других локальных вставок.
pub(super) fn insert_dm_message(
    store: &InMemorySocialStore,
    mut message: DmMessage,
) -> anyhow::Result<DmMessage> {
    let mut messages = store.messages.lock().map_err(|_| poisoned())?;
    if let Some(event_id) = message.call_event_id
        && let Some(existing) = messages
            .iter()
            .find(|row| row.call_event_id == Some(event_id))
    {
        return Ok(existing.clone());
    }
    if let Some(image_id) = message.image_id
        && messages.iter().any(|row| row.image_id == Some(image_id))
    {
        return Err(anyhow::anyhow!("direct message image is already attached"));
    }
    message.seq = messages
        .iter()
        .filter(|row| row.conversation_id == message.conversation_id)
        .map(|row| row.seq)
        .max()
        .unwrap_or(0)
        + 1;
    let mut conversations = store.conversations.lock().map_err(|_| poisoned())?;
    let conversation = conversations
        .iter_mut()
        .find(|row| row.id == message.conversation_id)
        .ok_or_else(|| anyhow::anyhow!("dm conversation was not found for message insert"))?;
    let recipient_id = if conversation.user_low_id == message.sender_user_id {
        conversation.user_high_id
    } else {
        conversation.user_low_id
    };
    if message.visible_to_user_id.is_none() {
        conversation.updated_at = message.created_at;
    }
    if message.unread_for(&recipient_id) {
        store.increment_unread(&message.conversation_id, &recipient_id, message.created_at)?;
    }
    messages.push(message.clone());
    Ok(message)
}
