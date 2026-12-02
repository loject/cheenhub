//! Интерактивная цитата из серверного представления оригинала.

use cheenhub_contracts::realtime::TextChatReply;
use dioxus::prelude::*;

/// Показывает оригинал или отметку удаления; переход возможен только к доступному сообщению.
#[component]
pub(super) fn ReplyQuote(
    reply: TextChatReply,
    animate: bool,
    on_jump: Option<EventHandler<String>>,
) -> Element {
    let available = reply.body.is_some() && reply.author_nickname.is_some();
    let message_id = reply.message_id.clone();
    let body = reply
        .body
        .as_deref()
        .filter(|body| !body.is_empty())
        .unwrap_or("Изображение");
    let class = if animate {
        "reply-quote reply-quote-enter"
    } else {
        "reply-quote"
    };
    rsx! {
        if available {
            button {
                r#type: "button",
                class: "{class} max-w-full min-w-0 rounded-lg border-l-2 border-blue-400/70 bg-blue-400/[0.06] px-3 py-1.5 text-left hover:bg-blue-400/10 focus-visible:ring-2 focus-visible:ring-blue-400",
                disabled: on_jump.is_none(),
                title: "Перейти к оригиналу",
                onclick: move |_| {
                    if let Some(handler) = on_jump { handler.call(message_id.clone()); }
                },
                span { class: "block truncate text-xs font-semibold text-blue-300", "{reply.author_nickname.as_deref().unwrap_or_default()}" }
                span { class: "reply-quote-text block whitespace-pre-wrap break-words text-xs leading-5 text-zinc-400", "{body}" }
            }
        } else {
            div { class: "{class} rounded-lg border-l-2 border-zinc-700 px-3 py-1.5 text-xs italic text-zinc-500", if reply.unavailable { "Не удалось загрузить цитату" } else { "Сообщение удалено" } }
        }
    }
}
