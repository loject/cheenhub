//! Согласование серверных снимков и событий одной комнаты независимо от порядка доставки.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use cheenhub_contracts::realtime::{TextChatMessage, TextChatReply};

use super::messages::mark_reply_original_deleted;

/// Известные редакции и удаления за время жизни панели комнаты.
///
/// События сохраняются даже для ещё не загруженных сообщений. Удаление необратимо;
/// содержимое удалённого сообщения и его цитат не остаётся в журнале редакций.
#[derive(Default)]
pub(super) struct MessageChanges {
    edits: HashMap<String, TextChatMessage>,
    deleted: HashSet<String>,
}

impl MessageChanges {
    /// Запоминает редакцию, не позволяя старому событию заменить новую версию.
    pub(super) fn record_edit(&mut self, mut message: TextChatMessage) {
        if message.edited_at.is_none() || self.is_deleted(&message.id) {
            return;
        }
        if let Some(reply) = message.reply.as_ref() {
            if is_deleted_reply(reply) {
                self.record_deletion(&reply.message_id);
            }
            if self.is_deleted(&reply.message_id) {
                let id = reply.message_id.clone();
                mark_reply_original_deleted(std::slice::from_mut(&mut message), &id);
            }
        }
        if let Some(saved) = self.edits.get_mut(&message.id) {
            merge_message_edit(saved, &message);
        } else {
            self.edits.insert(message.id.clone(), message);
        }
    }

    /// Запоминает подтверждённое удаление и очищает сохранённые редакции и цитаты.
    /// Возвращает true только при первом получении удаления.
    pub(super) fn record_deletion(&mut self, id: &str) -> bool {
        if !self.deleted.insert(id.to_owned()) {
            return false;
        }
        self.edits.remove(id);
        for message in self.edits.values_mut() {
            mark_reply_original_deleted(std::slice::from_mut(message), id);
        }
        true
    }

    /// Проверяет, известно ли подтверждённое удаление сообщения.
    pub(super) fn is_deleted(&self, id: &str) -> bool {
        self.deleted.contains(id)
    }

    /// Согласует список после любого поступления данных: истории, ответа RPC или события.
    ///
    /// Сохраняет самые новые редакции, удаляет известные tombstone и синхронизирует
    /// разные цитаты одного оригинала без дополнительных сетевых запросов.
    pub(super) fn reconcile(&mut self, messages: &mut Vec<TextChatMessage>) {
        for reply in messages.iter().filter_map(|message| message.reply.as_ref()) {
            if is_deleted_reply(reply) {
                self.record_deletion(&reply.message_id);
            }
        }
        messages.retain(|message| !self.is_deleted(&message.id));
        for message in messages.iter_mut() {
            if let Some(edit) = self.edits.get(&message.id) {
                merge_message_edit(message, edit);
            }
        }
        let mut projections = HashMap::<String, TextChatReply>::new();
        for message in messages.iter_mut() {
            if let Some(reply) = message.reply.as_mut() {
                if self.is_deleted(&reply.message_id) {
                    reply.body = None;
                    reply.author_nickname = None;
                    reply.edited_at = None;
                    reply.unavailable = false;
                } else if let Some(edit) = self.edits.get(&reply.message_id) {
                    apply_original_edit(reply, edit);
                }
                match projections.entry(reply.message_id.clone()) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(reply.clone());
                    }
                    std::collections::hash_map::Entry::Occupied(mut entry) => {
                        merge_projection(entry.get_mut(), reply);
                    }
                }
            }
        }
        for message in messages.iter_mut() {
            if let Some(reply) = message.reply.as_mut()
                && let Some(projection) = projections.get(&reply.message_id)
            {
                merge_projection(reply, projection);
            }
        }
    }
}

fn compare_revision(left: Option<&str>, right: Option<&str>) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => match (
            chrono::DateTime::parse_from_rfc3339(left),
            chrono::DateTime::parse_from_rfc3339(right),
        ) {
            (Ok(left), Ok(right)) => left.cmp(&right),
            _ => left.cmp(right),
        },
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

/// Отличает подтверждённое отсутствие оригинала от временного сбоя чтения цитаты.
pub(super) fn is_deleted_reply(reply: &TextChatReply) -> bool {
    !reply.unavailable && reply.body.is_none() && reply.author_nickname.is_none()
}

fn merge_projection(current: &mut TextChatReply, incoming: &TextChatReply) -> bool {
    if current.message_id != incoming.message_id || current == incoming || is_deleted_reply(current)
    {
        return false;
    }
    if is_deleted_reply(incoming)
        || (!incoming.unavailable
            && (current.unavailable
                || compare_revision(incoming.edited_at.as_deref(), current.edited_at.as_deref())
                    .is_gt()))
    {
        *current = incoming.clone();
        return true;
    }
    false
}

/// Обновляет текст сообщения и projection независимо; равная версия не заменяет свежий снимок.
pub(super) fn merge_message_edit(
    current: &mut TextChatMessage,
    incoming: &TextChatMessage,
) -> bool {
    if current.id != incoming.id
        || current.server_id != incoming.server_id
        || current.room_id != incoming.room_id
    {
        return false;
    }
    let mut changed = false;
    if compare_revision(incoming.edited_at.as_deref(), current.edited_at.as_deref()).is_gt() {
        current.body.clone_from(&incoming.body);
        current.edited_at.clone_from(&incoming.edited_at);
        changed = true;
    }
    if let Some(incoming_reply) = incoming.reply.as_ref() {
        if let Some(current_reply) = current.reply.as_mut() {
            changed |= merge_projection(current_reply, incoming_reply);
        } else {
            current.reply = Some(incoming_reply.clone());
            changed = true;
        }
    }
    changed
}

/// Применяет редакцию оригинала только к доступной цитате с более старой версией.
pub(super) fn apply_original_edit(reply: &mut TextChatReply, edited: &TextChatMessage) -> bool {
    if reply.message_id != edited.id
        || reply.unavailable
        || is_deleted_reply(reply)
        || !compare_revision(edited.edited_at.as_deref(), reply.edited_at.as_deref()).is_gt()
    {
        return false;
    }
    reply.body = Some(edited.body.chars().take(512).collect());
    reply.edited_at.clone_from(&edited.edited_at);
    true
}

#[cfg(test)]
mod tests;
