//! Переходы состава раскрытой папки с сохранением удаляемых строк.

use super::{interaction::Interaction, presence::use_rows, rail_server::RailServer};
use cheenhub_contracts::{rest::ServerSummary, server_layout::ServerRef};
use dioxus::prelude::*;
use uuid::Uuid;

/// Рендерит доступные серверы папки и удерживает уходящие до завершения перехода.
#[component]
pub(super) fn FolderMembers(
    members: Vec<(ServerSummary, Option<ServerRef>)>,
    folder_id: Uuid,
    present: bool,
    selectable: bool,
    active_server_id: Option<String>,
    connected_server_id: Option<String>,
    interaction: Interaction,
    on_select_server: EventHandler<String>,
) -> Element {
    let rows = use_rows(members, |(server, _)| server.id.clone());
    rsx! {
        for ((server, reference), open) in rows.into_iter().filter(|(_, open)| *open || present) {
            div { key: "{server.id}", class: "server-layout-item server-layout-child-item", "data-present": "{open}", "inert": (!(open && present)).then_some(""), "aria-hidden": !(open && present),
                div { class: "server-layout-item-clip",
                    RailServer { selectable, present: open && present, reference, parent_folder: Some(folder_id), active: active_server_id.as_deref() == Some(server.id.as_str()), voice_connected: connected_server_id.as_deref() == Some(server.id.as_str()), server, interaction, on_select_server }
                }
            }
        }
    }
}
