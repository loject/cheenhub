//! Выбор оригинала ответа в пределах текущей комнаты.

use cheenhub_contracts::realtime::TextChatMessage;
use dioxus::prelude::*;

use crate::features::message_composer::{MessageComposeState, ReplyTarget};

/// Выбирает только сообщение из текущей истории, не изменяя активную отправку.
pub(super) fn use_reply_selection(
    mut state: MessageComposeState,
    messages: Signal<Vec<TextChatMessage>>,
) -> EventHandler<String> {
    use_callback(move |message_id: String| {
        if (state.is_sending)() {
            return;
        }
        if let Some(original) = messages.read().iter().find(|m| m.id == message_id) {
            state.reply_target.set(Some(ReplyTarget {
                message_id: original.id.clone(),
                author: original.author_nickname.clone(),
                body: if original.body.is_empty() {
                    "Изображение".to_owned()
                } else {
                    original.body.clone()
                },
            }));
            debug!(%message_id, "selected message reply target");
        }
    })
}

/// Переходит к оригиналу через общий механизм навигации истории комнаты.
pub(super) fn use_reply_jump(
    target: super::history::HistoryTarget,
    history: super::history::HistoryState,
    anchors: super::scroll_anchor_runtime::AnchorElements,
    navigation: super::message_navigation::MessageNavigation,
) -> EventHandler<String> {
    use_callback(move |message_id: String| {
        navigation.jump(target.clone(), history, anchors, message_id)
    })
}
