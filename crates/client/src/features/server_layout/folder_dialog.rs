//! Диалог изменения свойств или расформирования существующей папки.

use crate::features::app::components::modal::Modal;
use cheenhub_contracts::server_layout::{
    FolderColor, LayoutOperation, MAX_FOLDER_NAME_CHARS, ServerFolder,
};
use dioxus::prelude::*;

/// Действие, требующее отдельного диалога.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DialogKind {
    Rename,
    Color,
    Dissolve,
}

fn color_hex(color: FolderColor) -> String {
    format!("#{:02x}{:02x}{:02x}", color.red, color.green, color.blue)
}

fn parse_color(value: &str) -> Option<FolderColor> {
    let value = value.strip_prefix('#')?;
    if value.len() != 6 || !value.is_ascii() {
        return None;
    }
    let component = |start| u8::from_str_radix(&value[start..start + 2], 16).ok();
    Some(FolderColor {
        red: component(0)?,
        green: component(2)?,
        blue: component(4)?,
    })
}

#[component]
pub(super) fn FolderDialog(
    folder: ServerFolder,
    kind: DialogKind,
    open: bool,
    on_apply: EventHandler<LayoutOperation>,
    on_close: EventHandler<()>,
) -> Element {
    let mut name = use_signal(|| folder.name.clone());
    let mut color = use_signal(|| {
        folder
            .color
            .map(color_hex)
            .unwrap_or_else(|| "#64748b".to_owned())
    });
    let reset_name = folder.name.clone();
    let reset_color = folder
        .color
        .map(color_hex)
        .unwrap_or_else(|| "#64748b".to_owned());
    let onmounted = super::presence::use_dialog_reopen(
        open,
        EventHandler::new(move |_| {
            name.set(reset_name.clone());
            color.set(reset_color.clone());
        }),
    );
    let folder_id = folder.id;
    let title = match kind {
        DialogKind::Rename => "Переименовать папку",
        DialogKind::Color => "Цвет папки",
        DialogKind::Dissolve => "Расформировать папку",
    };
    let valid = match kind {
        DialogKind::Rename => {
            !name().trim().is_empty() && name().trim().chars().count() <= MAX_FOLDER_NAME_CHARS
        }
        DialogKind::Color => parse_color(&color()).is_some(),
        DialogKind::Dissolve => true,
    };
    rsx! {
        Modal { title, max_width: None, on_close,
            form { class: "flex flex-col gap-4", tabindex: "-1", onmounted,
                onsubmit: move |event| {
                    event.prevent_default();
                    let operation = match kind {
                        DialogKind::Rename if valid => LayoutOperation::RenameFolder { folder_id, name: name().trim().to_owned() },
                        DialogKind::Color => { let Some(color) = parse_color(&color()) else { return; }; LayoutOperation::SetFolderColor { folder_id, color: Some(color) } },
                        DialogKind::Dissolve => LayoutOperation::DissolveFolder { folder_id },
                        _ => return,
                    };
                    on_apply.call(operation);
                },
                match kind {
                    DialogKind::Rename => rsx! { label { class: "text-sm text-zinc-300", "Название", input { class: "mt-2 w-full rounded-xl border border-zinc-700 bg-zinc-900 p-3 text-zinc-100", value: name(), oninput: move |event| name.set(event.value()) } } },
                    DialogKind::Color => rsx! {
                        label { class: "flex items-center justify-between gap-3 text-sm text-zinc-300", "Цвет папки", input { r#type: "color", class: "h-11 w-20 cursor-pointer rounded-lg border border-zinc-700 bg-zinc-900 p-1", value: color(), oninput: move |event| color.set(event.value()), onchange: move |event| color.set(event.value()) } }
                        button { r#type: "button", class: "rounded-xl border border-zinc-700 px-4 py-2 text-sm text-zinc-300 hover:bg-zinc-800", onclick: move |_| on_apply.call(LayoutOperation::SetFolderColor { folder_id, color: None }), "Сбросить цвет" }
                    },
                    DialogKind::Dissolve => rsx! { p { class: "break-words text-sm leading-6 text-zinc-300", "Папка «{folder.name}» исчезнет. Все серверы останутся в списке на её месте, в прежнем порядке." } },
                }
                div { class: "server-layout-flow", "data-open": "{kind == DialogKind::Rename && name().trim().chars().count() > MAX_FOLDER_NAME_CHARS}", "aria-hidden": !(kind == DialogKind::Rename && name().trim().chars().count() > MAX_FOLDER_NAME_CHARS),
                    div { class: "server-layout-flow-clip", p { class: "text-xs text-red-300", "Название должно содержать не более {MAX_FOLDER_NAME_CHARS} символов." } }
                }
                div { class: "flex justify-end gap-2",
                    button { r#type: "button", class: "rounded-xl border border-zinc-700 px-4 py-2.5 text-sm text-zinc-300 hover:bg-zinc-800", onclick: move |_| on_close.call(()), "Отмена" }
                    button { r#type: "submit", disabled: !valid, class: if kind == DialogKind::Dissolve { "rounded-xl bg-red-600 px-4 py-2.5 text-sm font-semibold text-white hover:bg-red-500" } else { "rounded-xl bg-accent px-4 py-2.5 text-sm font-semibold text-white disabled:opacity-40" }, if kind == DialogKind::Dissolve { "Расформировать" } else { "Сохранить" } }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
