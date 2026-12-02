//! Обработка входящих событий и подтверждённых изменений сообщений комнаты.

use std::time::Duration;

use cheenhub_contracts::realtime::TextChatMessage;
use dioxus::prelude::*;
use futures_util::StreamExt;

use crate::features::runtime::sleep_duration;

use super::history::{HistoryState, HistoryTarget};
use super::messages::{append_message, mark_reply_original_deleted, remove_message};
use super::realtime::{self, TextChatEvent};
use super::room_pins::RoomPinsState;
use super::scroll::ScrollCommand;

/// Применяет подтверждённую редакцию к истории и закреплениям комнаты.
pub(super) fn apply_edit(mut history: HistoryState, pins: RoomPinsState, message: TextChatMessage) {
    if history.changes.peek().is_deleted(&message.id) {
        return;
    }
    history.changes.write().record_edit(message.clone());
    debug!(message_id = %message.id, "reconciled confirmed room message edit");
    let mut current = (history.messages)();
    history.changes.write().reconcile(&mut current);
    if current != *history.messages.peek() {
        history.messages.set(current);
    }
    pins.apply_edited_message(&message);
}

/// Запоминает удаление сразу, а строку убирает после анимации.
/// Повторные подтверждения не запускают дополнительную анимацию.
pub(super) fn apply_deletion(
    mut history: HistoryState,
    pins: RoomPinsState,
    mut removing: Signal<Vec<String>>,
    mut editing: Signal<Option<TextChatMessage>>,
    id: String,
) {
    let first = history.changes.write().record_deletion(&id);
    if first {
        debug!(message_id = %id, "confirmed room message deletion");
    }
    if editing
        .peek()
        .as_ref()
        .is_some_and(|active| active.id == id)
    {
        editing.set(None);
    }
    pins.original_deleted(&id);
    pins.remove(&id);
    let mut current = (history.messages)();
    if mark_reply_original_deleted(&mut current, &id) {
        history.messages.set(current);
    }
    if !history
        .messages
        .peek()
        .iter()
        .any(|message| message.id == id)
    {
        removing.write().retain(|value| value != &id);
        return;
    }
    if !removing.peek().contains(&id) {
        removing.write().push(id.clone());
    }
    spawn(async move {
        sleep_duration(Duration::from_millis(220)).await;
        remove_message(&mut history.messages, &id);
        removing.write().retain(|value| value != &id);
    });
}

/// Подписывается на события текущей комнаты и согласует их с локальной историей.
pub(super) fn use_room_events(
    target: HistoryTarget,
    mut history: HistoryState,
    pins: RoomPinsState,
    removing: Signal<Vec<String>>,
    editing: Signal<Option<TextChatMessage>>,
) {
    use_hook(move || {
        let mut receiver = realtime::subscribe_text_chat(&target.realtime);
        spawn(async move {
            while let Some(event) = receiver.next().await {
                match event {
                    TextChatEvent::Created(message)
                        if message.server_id == target.server_id
                            && message.room_id == target.room_id =>
                    {
                        if append_message(
                            &mut history.messages,
                            &mut history.appearing_message_ids,
                            history.changes,
                            message,
                        ) && (history.is_near_bottom)()
                        {
                            history.pending_scroll.set(Some(ScrollCommand::Bottom));
                        }
                    }
                    TextChatEvent::Edited(message)
                        if message.server_id == target.server_id
                            && message.room_id == target.room_id =>
                    {
                        apply_edit(history, pins, message);
                    }
                    TextChatEvent::Deleted(payload)
                        if payload.server_id == target.server_id
                            && payload.room_id == target.room_id =>
                    {
                        apply_deletion(history, pins, removing, editing, payload.message_id);
                    }
                    _ => {}
                }
            }
        });
    });
}
