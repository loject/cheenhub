//! Переходы между состояниями загрузки, ошибки и пустого каталога в рабочей области.

use super::{empty_servers_panel::EmptyServersPanel, server_list_error::ServerListError};
use dioxus::prelude::*;

#[component]
pub(super) fn ServerCatalogPanel(
    visible: bool,
    empty: bool,
    failed: bool,
    loading: bool,
    on_retry: EventHandler<()>,
    on_create: EventHandler<()>,
) -> Element {
    let show_error = visible && failed;
    let show_empty = visible && empty;
    let show_loading = visible && loading && !failed;
    rsx! {
        div { class: "server-catalog-panel absolute inset-y-0 right-0 left-[76px] z-10 grid min-w-0", "data-open": "{show_error || show_empty || show_loading}",
            div { class: "server-catalog-state col-start-1 row-start-1 flex min-w-0 items-center justify-center p-6", "data-open": "{show_error}", "inert": (!show_error).then_some(""), "aria-hidden": !show_error,
                ServerListError { is_loading: loading, on_retry }
            }
            div { class: "server-catalog-state col-start-1 row-start-1 flex min-w-0", "data-open": "{show_empty}", "inert": (!show_empty).then_some(""), "aria-hidden": !show_empty,
                EmptyServersPanel { on_create_server: on_create }
            }
            div { class: "server-catalog-state col-start-1 row-start-1 flex items-center justify-center gap-3 text-sm text-zinc-400", "data-open": "{show_loading}", "aria-hidden": !show_loading,
                span { class: "server-catalog-spinner size-5 animate-spin rounded-full border-2 border-zinc-700 border-t-accent", "aria-hidden": "true" }
                span { role: "status", "Загружаем серверы…" }
            }
        }
    }
}
