//! Удерживает строки сохранённой папки до завершения перехода выхода.

use super::{catalog_cache::CachedServer, offline_catalog::server_tile, presence::use_rows};
use dioxus::prelude::*;

/// Отображает записи папки и завершает их выход до удаления из DOM.
#[component]
pub(super) fn OfflineFolderMembers(members: Vec<CachedServer>) -> Element {
    let rows = use_rows(members, |server| server.id.clone());
    rsx! {
        for (server, present) in rows {
            div { key: "{server.id}", class: "server-layout-item server-layout-child-item", "data-present": "{present}", "aria-hidden": !present,
                div { class: "server-layout-item-clip", {server_tile(server)} }
            }
        }
    }
}
