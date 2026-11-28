//! Выбор серверов и названия новой папки.

use crate::features::app::components::modal::Modal;
use cheenhub_contracts::server_layout::{LayoutOperation, MAX_FOLDER_NAME_CHARS, ServerRef};
use dioxus::prelude::*;
use uuid::Uuid;

#[component]
pub(super) fn CreateFolderModal(
    anchor: ServerRef,
    candidates: Vec<(ServerRef, String)>,
    open: bool,
    on_create: EventHandler<LayoutOperation>,
    on_close: EventHandler<()>,
) -> Element {
    let mut name = use_signal(|| "Новая папка".to_owned());
    let mut selected = use_signal(|| vec![anchor]);
    let onmounted = super::presence::use_dialog_reopen(
        open,
        EventHandler::new(move |_| {
            name.set("Новая папка".to_owned());
            selected.set(vec![anchor]);
        }),
    );
    let can_create = selected().len() >= 2
        && !name().trim().is_empty()
        && name().trim().chars().count() <= MAX_FOLDER_NAME_CHARS;
    rsx! {
        Modal { title: "Создать папку", max_width: Some("max-w-[420px]"), on_close,
            form { class: "flex min-h-0 flex-col gap-3", tabindex: "-1", onmounted,
                onsubmit: move |event| {
                    event.prevent_default();
                    if can_create { on_create.call(LayoutOperation::CreateFolder { folder_id: Uuid::new_v4(), name: name().trim().to_owned(), anchor, servers: selected() }); }
                },
                label { class: "text-sm text-zinc-300", "Название",
                    input { class: "mt-1 w-full rounded-xl border border-zinc-700 bg-zinc-900 p-3 text-zinc-100", value: name(), oninput: move |event| name.set(event.value()) }
                }
                div { class: "server-layout-flow", "data-open": "{name().trim().chars().count() > MAX_FOLDER_NAME_CHARS}", "aria-hidden": !(name().trim().chars().count() > MAX_FOLDER_NAME_CHARS),
                    div { class: "server-layout-flow-clip", p { class: "text-xs text-red-300", "Название должно содержать не более {MAX_FOLDER_NAME_CHARS} символов." } }
                }
                p { class: "text-sm text-zinc-400", "Выбери минимум два сервера." }
                div { class: "max-h-[45dvh] space-y-1 overflow-y-auto",
                    for (reference,label) in candidates {
                        label { key: "{reference.instance_id}:{reference.server_id}", class: "flex cursor-pointer items-center gap-3 rounded-xl bg-zinc-900 px-3 py-2 text-sm text-zinc-200",
                            input { r#type: "checkbox", class: "size-4 accent-accent", checked: selected().contains(&reference), disabled: reference == anchor,
                                onchange: move |_| selected.with_mut(|values| { if values.contains(&reference) { values.retain(|value| *value != reference); } else { values.push(reference); } })
                            }
                            span { class: "min-w-0 break-words", "{label}" }
                        }
                    }
                }
                button { r#type: "submit", disabled: !can_create, class: "rounded-xl bg-accent px-4 py-3 text-sm font-semibold text-white disabled:opacity-40", "Создать папку" }
            }
        }
    }
}
