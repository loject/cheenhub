//! Отображение папки с локальным состоянием раскрытия и миниатюрами серверов.

use super::{
    drop_zones::DropZones,
    interaction::{DropTarget, Interaction, MenuEntity},
};
use crate::features::app::components::voice_connected_badge::VoiceConnectedBadge;
use cheenhub_contracts::server_layout::{FolderPosition, MovePosition, ServerFolder};
use dioxus::prelude::*;
use dioxus_sdk_storage::{LocalStorage, StorageBacking};
use uuid::Uuid;

#[component]
pub(super) fn FolderView(
    folder: ServerFolder,
    previews: Vec<(String, String, Option<String>)>,
    active_server: Option<String>,
    #[props(default = true)] present: bool,
    #[props(default)] voice_connected: bool,
    user_id: Uuid,
    instance_id: Uuid,
    children: Element,
    on_menu: Option<EventHandler<f64>>,
    interaction: Option<Interaction>,
) -> Element {
    let key = format!(
        "cheenhub.server-layout.expanded.v1.{instance_id}.{user_id}.{}",
        folder.id
    );
    let mut expanded = use_signal(|| {
        LocalStorage::get::<bool>(&key)
            .or_else(|| {
                LocalStorage::get(&format!(
                    "cheenhub.server-layout.expanded.v1:{instance_id}:{user_id}:{}",
                    folder.id
                ))
            })
            .unwrap_or(false)
    });
    use_effect(move || {
        if let Err(error) = LocalStorage::try_set(key.clone(), &expanded()) {
            debug!(%error, "could not persist local folder expansion");
        }
    });
    let style = folder
        .color
        .map(|color| {
            format!(
                "background-color: rgba({}, {}, {}, 0.22); border-color: rgb({}, {}, {});",
                color.red, color.green, color.blue, color.red, color.green, color.blue
            )
        })
        .unwrap_or_default();
    let folder_id = folder.id;
    let entity = MenuEntity::Folder(folder_id);
    let onmounted = super::touch::use_row(
        interaction.map(|interaction| interaction.touch),
        present.then_some(entity),
        None,
    );
    let visual_key = present.then_some(super::motion::RowKey::Folder(folder_id));
    let (motion_anchor, motion_surface) = super::motion::use_anchor(
        interaction.map(|interaction| interaction.motion),
        visual_key,
        None,
    );
    let motion_style = interaction
        .map(|interaction| interaction.motion.style(visual_key))
        .unwrap_or_default();
    let touch_name = folder.name.clone();
    let key_name = folder.name.clone();
    let mut auto_expanded = use_signal(|| false);
    let mut navigation_dismissed = use_signal(|| false);
    use_effect(use_reactive!(|active_server| {
        let _ = active_server;
        navigation_dismissed.set(false);
    }));
    let center = DropTarget::Move(MovePosition::IntoFolder {
        folder_id,
        position: FolderPosition::Last,
    });
    let source = interaction.and_then(|interaction| (interaction.dragged)());
    let armed = interaction
        .and_then(|interaction| (interaction.hover)())
        .is_some_and(|hover| hover.target == center && hover.armed);
    use_effect(move || {
        if let Some(interaction) = interaction {
            if (interaction.dragged)().is_none() {
                auto_expanded.set(false);
            } else if (interaction.hover)()
                .is_some_and(|hover| hover.target == center && hover.armed)
            {
                auto_expanded.set(true);
            }
        } else {
            auto_expanded.set(false);
        }
    });
    let active = active_server.is_some();
    let opened = expanded()
        || (active && !navigation_dismissed())
        || (source.is_some() && (armed || auto_expanded()));
    let dragging = source.is_some();
    use_effect(use_reactive!(|opened, dragging, present| {
        if let Some(interaction) = interaction {
            interaction
                .touch
                .folder_visibility(folder_id, opened && present);
            interaction.touch.invalidate_geometry();
        }
        debug!(%folder_id, opened, dragging, "updated server folder visibility");
    }));
    use_drop(move || {
        if let Some(interaction) = interaction {
            interaction.touch.folder_visibility(folder_id, false);
        }
    });
    let count = folder.servers.len();
    let mut title = format!("{} · {} серверов", folder.name, count);
    if active {
        title.push_str(" · выбранный сервер");
    }
    if voice_connected {
        title.push_str(" · активное голосовое подключение");
    }
    let missing = count.saturating_sub(previews.len());
    let miniature_rows = super::presence::use_rows(
        previews
            .iter()
            .take(4)
            .cloned()
            .enumerate()
            .collect::<Vec<_>>(),
        |(_, (id, _, _))| id.clone(),
    );
    let clip_mounted =
        super::touch::use_folder_clip(interaction.map(|interaction| interaction.touch), folder_id);

    rsx! {
        div { class: "w-12", onmounted: motion_anchor,
            div { class: "server-layout-row-motion", onmounted: motion_surface, style: motion_style,
            div { class: "relative",
                style: if interaction.is_some_and(|interaction| interaction.enabled) { "touch-action: none; user-select: none;" } else { "" },
                onpointerdown: move |event| { if let Some(interaction) = interaction.filter(|interaction| interaction.enabled) { interaction.touch.start(interaction,entity,touch_name.clone(),event); } },
                draggable: if interaction.is_some_and(|interaction| interaction.enabled) { "true" } else { "false" },
                ondragstart: move |event| { if let Some(interaction) = interaction.filter(|interaction| interaction.enabled) { event.stop_propagation(); interaction.begin(MenuEntity::Folder(folder_id)); } else { event.prevent_default(); } },
                ondragend: move |event| { event.stop_propagation(); if let Some(interaction) = interaction { interaction.clear_drag(); } },
            button {
                onmounted,
                r#type: "button", class: "server-folder-button relative flex size-12 items-center justify-center rounded-2xl border border-zinc-700 bg-zinc-800/80 hover:border-accent/70 focus-visible:outline focus-visible:outline-accent",
                style, title: "{title}", "aria-label": "{title}", "aria-expanded": opened,
                oncontextmenu: move |event| {
                    if let Some(on_menu) = on_menu { event.prevent_default(); event.stop_propagation(); if !interaction.is_some_and(|interaction| interaction.touch.blocks_context()) { on_menu.call(event.client_coordinates().y); } }
                },
                onkeydown: move |event| {
                    if let Some(interaction) = interaction.filter(|interaction| interaction.enabled) && (event.key() == Key::Named(NamedKey::ContextMenu) || (event.key() == Key::Named(NamedKey::F10) && event.modifiers().contains(Modifiers::SHIFT))) {
                        event.prevent_default(); event.stop_propagation(); interaction.open_keyboard_menu(entity, key_name.clone());
                    }
                },
                onclick: move |_| {
                    if !present || interaction.is_some_and(|interaction| interaction.touch.blocks_click(entity)) { return; }
                    let next = !opened;
                    navigation_dismissed.set(!next && active);
                    expanded.set(next);
                    debug!(%folder_id, expanded = next, "changed local server folder expansion");
                },
                span { class: "server-layout-selection absolute -left-3 h-7 w-1 rounded-r-full bg-accent", "data-selected": "{active && !opened}", "aria-hidden": "true" }
                VoiceConnectedBadge { visible: voice_connected && !opened }
                div { class: "server-folder-icon absolute inset-0 flex items-center justify-center", "data-open": "{opened}", "aria-hidden": "true",
                    svg { class: "size-6 text-zinc-200", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                        path { d: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" }
                    }
                }
                div { class: "server-folder-preview absolute inset-0 flex items-center justify-center", "data-open": "{opened}", "aria-hidden": "true",
                    div { class: "server-folder-miniatures",
                        for ((index,(id,name,avatar_url)), live) in miniature_rows {
                            super::folder_preview_avatar::FolderPreviewAvatar { key: "{id}", id, name, avatar_url, index, present: live && present, folder_id, motion: interaction.map(|interaction| interaction.motion) }
                        }
                    }
                    if previews.is_empty() { span { class: "text-sm text-zinc-400", "{count}" } }
                }
            }
                if let Some(interaction) = interaction {
                    if present && source != Some(MenuEntity::Folder(folder_id)) {
                        DropZones { interaction, before: Some(DropTarget::Move(MovePosition::BeforeFolder(folder_id))), after: Some(DropTarget::Move(MovePosition::AfterFolder(folder_id))), center: (!matches!(source,Some(MenuEntity::Folder(_)))).then_some(center) }
                    }
                }
            }
            div {
                class: "server-folder-content",
                onmounted: clip_mounted,
                "data-open": "{opened}",
                "data-dragging": "{dragging}",
                "aria-hidden": !opened,
                "inert": (!opened).then_some(""),
                div { class: "server-folder-content-clip",
                    div { class: if interaction.is_some() { "mt-1 rounded-xl bg-zinc-800/40 py-1" } else { "mt-1 space-y-1 rounded-xl bg-zinc-800/40 py-1" },
                        {children}
                        div { class: "server-layout-flow", "data-open": "{missing > 0}", "aria-hidden": missing == 0,
                            div { class: "server-layout-flow-clip",
                                div { class: "text-center text-[10px] text-zinc-400", title: "Часть серверов сейчас недоступна", "+{missing}" }
                            }
                        }
                    }
                }
            }
            }
        }
    }
}
