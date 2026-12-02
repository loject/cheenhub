//! Вспомогательные функции списка сообщений текстового чата.

use cheenhub_contracts::realtime::TextChatMessage;
use dioxus::prelude::*;

pub(super) fn append_message(
    messages: &mut Signal<Vec<TextChatMessage>>,
    appearing_message_ids: &mut Signal<Vec<String>>,
    mut changes: Signal<super::message_changes::MessageChanges>,
    message: TextChatMessage,
) -> bool {
    let mut next_messages = messages();
    let message_id = message.id.clone();
    if changes.peek().is_deleted(&message_id) {
        return false;
    }
    let inserted = if let Some(saved) = next_messages
        .iter_mut()
        .find(|saved| saved.id == message_id)
    {
        super::message_changes::merge_message_edit(saved, &message);
        false
    } else {
        next_messages.push(message);
        true
    };
    changes.write().reconcile(&mut next_messages);
    let inserted = inserted && next_messages.iter().any(|message| message.id == message_id);
    if next_messages != *messages.peek() {
        messages.set(next_messages);
    }
    if !inserted {
        return false;
    }
    let mut next_appearing_message_ids = appearing_message_ids();
    next_appearing_message_ids.push(message_id);
    appearing_message_ids.set(next_appearing_message_ids);

    true
}

pub(super) fn prepend_messages(
    messages: &mut Signal<Vec<TextChatMessage>>,
    mut changes: Signal<super::message_changes::MessageChanges>,
    incoming: Vec<TextChatMessage>,
) {
    let mut saved_messages = messages();
    let mut next_messages = Vec::new();
    for message in incoming {
        if let Some(saved) = saved_messages
            .iter_mut()
            .find(|saved| saved.id == message.id)
        {
            super::message_changes::merge_message_edit(saved, &message);
        } else {
            next_messages.push(message);
        }
    }
    next_messages.extend(saved_messages);
    changes.write().reconcile(&mut next_messages);
    messages.set(next_messages);
}

/// Удаляет сообщение из списка по идентификатору.
pub(super) fn remove_message(messages: &mut Signal<Vec<TextChatMessage>>, message_id: &str) {
    let mut current = messages();
    mark_reply_original_deleted(&mut current, message_id);
    let next = current.into_iter().filter(|m| m.id != message_id).collect();
    messages.set(next);
}

/// Согласует редакцию сообщения и независимые редакции его цитат.
pub(super) fn apply_message_edit(
    messages: &mut [TextChatMessage],
    edited: TextChatMessage,
) -> bool {
    if edited.edited_at.is_none() {
        return false;
    }
    let mut changed = false;
    for message in messages
        .iter_mut()
        .filter(|m| m.server_id == edited.server_id && m.room_id == edited.room_id)
    {
        if message.id == edited.id {
            changed |= super::message_changes::merge_message_edit(message, &edited);
        }
        if let Some(reply) = message.reply.as_mut() {
            changed |= super::message_changes::apply_original_edit(reply, &edited);
        }
    }
    changed
}

/// Заменяет цитаты удалённого оригинала отметкой без сохранения его содержимого.
pub(super) fn mark_reply_original_deleted(
    messages: &mut [TextChatMessage],
    message_id: &str,
) -> bool {
    let mut changed = false;
    for message in messages {
        if let Some(reply) = message.reply.as_mut()
            && reply.message_id == message_id
            && !super::message_changes::is_deleted_reply(reply)
        {
            reply.author_nickname = None;
            reply.body = None;
            reply.edited_at = None;
            reply.unavailable = false;
            changed = true;
        }
    }
    changed
}

pub(crate) fn is_appearing_message(message_id: &str, appearing_message_ids: &[String]) -> bool {
    appearing_message_ids
        .iter()
        .any(|appearing_message_id| appearing_message_id == message_id)
}

/// Группирует соседние сообщения одного автора без изменения порядка сообщений.
pub(crate) fn group_consecutive_messages(
    messages: &[TextChatMessage],
) -> Vec<Vec<TextChatMessage>> {
    let mut groups = Vec::<Vec<TextChatMessage>>::new();

    for message in messages {
        match groups.last_mut() {
            Some(group)
                if group.last().is_some_and(|last| {
                    last.author_user_id == message.author_user_id
                        && super::message_date::message_day_key(&last.created_at)
                            == super::message_date::message_day_key(&message.created_at)
                }) =>
            {
                group.push(message.clone());
            }
            _ => groups.push(vec![message.clone()]),
        }
    }

    groups
}

#[cfg(test)]
mod tests;
