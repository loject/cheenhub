//! Кнопка сервера с локальными событиями сортировки и контекстного меню.

use super::{
    drop_zones::DropZones,
    interaction::{DropTarget, Interaction, MenuEntity, MenuTarget},
};
use crate::features::app::components::server_rail_button::ServerRailButton;
use cheenhub_contracts::{
    rest::ServerSummary,
    server_layout::{FolderPosition, MovePosition, ServerRef},
};
use dioxus::prelude::*;

#[component]
pub(super) fn RailServer(
    server: ServerSummary,
    reference: Option<ServerRef>,
    parent_folder: Option<uuid::Uuid>,
    active: bool,
    selectable: bool,
    #[props(default = true)] present: bool,
    voice_connected: bool,
    interaction: Interaction,
    on_select_server: EventHandler<String>,
) -> Element {
    let mut interaction = interaction;
    let can_move = present && interaction.enabled && reference.is_some();
    let can_drag = can_move;
    let source = (interaction.dragged)();
    let entity = reference.filter(|_| present).map(MenuEntity::Server);
    let onmounted = super::touch::use_row(Some(interaction.touch), entity, parent_folder);
    let visual_key = present
        .then(|| super::motion::RowKey::server(&server.id))
        .flatten();
    let (motion_anchor, motion_surface) =
        super::motion::use_anchor(Some(interaction.motion), visual_key, parent_folder);
    let motion_style = interaction.motion.style(visual_key);
    let flying = interaction
        .motion
        .flying(super::motion::RowKey::server(&server.id));
    let touch_name = server.name.clone();
    let on_select_server = EventHandler::new(move |id: String| {
        if selectable
            && present
            && !entity.is_some_and(|entity| interaction.touch.blocks_click(entity))
        {
            on_select_server.call(id);
        }
    });
    let name = server.name.clone();
    let key_name = name.clone();
    rsx! {
        div { onmounted: motion_anchor,
        div {
            onmounted: motion_surface,
            class: "server-layout-row-motion relative",
            "data-flying": "{flying}",
            style: if can_move { format!("{motion_style} touch-action: none; user-select: none;") } else { motion_style },
            onpointerdown: move |event| { if can_move && let Some(entity) = entity { interaction.touch.start(interaction,entity,touch_name.clone(),event); } },
            draggable: if can_drag { "true" } else { "false" },
            oncontextmenu: move |event| {
                if can_move {
                    event.prevent_default();
                    if interaction.touch.blocks_context() { return; } event.stop_propagation();
                    if let Some(server) = reference { interaction.menu.set(Some(MenuTarget { entity: MenuEntity::Server(server), name: name.clone(), y: event.client_coordinates().y })); }
                }
            },
            onkeydown: move |event| {
                if can_move && (event.key() == Key::Named(NamedKey::ContextMenu) || (event.key() == Key::Named(NamedKey::F10) && event.modifiers().contains(Modifiers::SHIFT))) {
                    event.prevent_default(); event.stop_propagation();
                    if let Some(server) = reference { interaction.open_keyboard_menu(MenuEntity::Server(server), key_name.clone()); }
                }
            },
            ondragstart: move |event| {
                if can_drag { event.stop_propagation(); if let Some(server) = reference { interaction.begin(MenuEntity::Server(server)); } }
                else { event.prevent_default(); }
            },
            ondragend: move |event| { event.stop_propagation(); interaction.clear_drag(); },
            ServerRailButton { server, active, voice_connected, on_select_server, onmounted, disabled: !selectable || !present }
            if present && reference.is_some_and(|reference| source != Some(MenuEntity::Server(reference))) {
                if let Some(reference) = reference {
                    if let Some(folder_id) = parent_folder {
                        if !matches!(source,Some(MenuEntity::Folder(_))) {
                            DropZones { interaction, before: Some(DropTarget::Move(MovePosition::IntoFolder { folder_id, position:FolderPosition::Before(reference) })), after: Some(DropTarget::Move(MovePosition::IntoFolder { folder_id,position:FolderPosition::After(reference) })) }
                        }
                    } else {
                        DropZones { interaction, before: Some(DropTarget::Move(MovePosition::Before(reference))), after: Some(DropTarget::Move(MovePosition::After(reference))), center: (!matches!(source,Some(MenuEntity::Folder(_)))).then_some(DropTarget::Group(reference)) }
                    }
                }
            }
        }
        }
    }
}
