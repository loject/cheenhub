//! Превью выбранного оригинала с обратимым сворачиванием.

use super::ReplyTarget;
use dioxus::prelude::*;

/// Показывает оригинал над формой; закрытие не удаляет содержимое до сворачивания.
#[component]
pub(super) fn ReplyPreview(
    target: Option<ReplyTarget>,
    busy: bool,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut content_height = use_signal(|| 0.0);
    let mut retained = use_signal(|| target.clone());
    use_effect(use_reactive((&target,), move |(target,)| {
        if let Some(value) = target {
            retained.set(Some(value));
        }
    }));
    let open = target.is_some();
    let shown = target.or_else(|| retained.read().clone());
    let height = if open { content_height() } else { 0.0 };
    rsx! {
        div {
            class: if open { "reply-preview-motion reply-preview-open" } else { "reply-preview-motion" },
            style: "height: {height}px",
            "aria-hidden": (!open).then_some("true"),
            div {
                class: "overflow-hidden",
                onresize: move |event| {
                    let Ok(size) = event.get_border_box_size() else {
                        return;
                    };
                    let height = size.height;
                    if height.is_finite() && height >= 0.0 && height != *content_height.peek() {
                        content_height.set(height);
                    }
                },
                if let Some(value) = shown {
                    div { class: "mb-2 flex min-w-0 items-start gap-3 rounded-xl border-l-2 border-blue-400 bg-white/[0.04] px-3 py-2",
                        div { class: "min-w-0 flex-1",
                            p { class: "truncate text-xs font-medium text-blue-300", "Ответ для {value.author}" }
                            p { class: "reply-preview-text whitespace-pre-wrap break-words text-xs leading-5 text-zinc-300", "{value.body}" }
                        }
                        button {
                            r#type: "button",
                            class: "shrink-0 rounded-lg px-2 py-1 text-zinc-400 hover:bg-white/10 hover:text-white focus-visible:ring-2 focus-visible:ring-blue-400",
                            disabled: busy || !open,
                            tabindex: if open { "0" } else { "-1" },
                            title: "Отменить ответ",
                            "aria-label": "Отменить ответ",
                            onclick: move |_| on_cancel.call(()),
                            "×"
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
