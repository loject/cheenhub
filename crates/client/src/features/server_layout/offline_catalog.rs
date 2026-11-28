//! Локальный каталог и переходы строк в пределах одного аккаунта.

use super::{
    cache,
    catalog_cache::CachedServer,
    folder_view::FolderView,
    offline_folder_members::OfflineFolderMembers,
    presence::use_rows,
    projection::{self, Entry},
};
use crate::features::app::components::server_avatar::ServerAvatar;
use dioxus::prelude::*;
use uuid::Uuid;

/// Показывает кеш одного аккаунта и удерживает строки на время перехода.
#[component]
pub(super) fn OfflineCatalog(user_id: Uuid, compact: bool, refresh_attempt: u32) -> Element {
    let resource = use_resource(use_reactive!(|refresh_attempt| {
        let _ = refresh_attempt;
        async move { cache::load_preview_async(user_id).await }
    }));
    let loading = resource.read().is_none();
    let preview = resource
        .read()
        .as_ref()
        .and_then(Clone::clone)
        .unwrap_or_default();
    let instance = preview
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.instance_id);
    let entries = projection::project(
        preview.catalog,
        preview.snapshot.as_ref(),
        preview.include_unordered,
        |server| server.id.as_str(),
    );
    let empty = entries.is_empty();
    let rows = use_rows(
        entries.into_iter().map(|entry| (instance, entry)).collect(),
        |(instance, entry)| match entry {
            Entry::Server(server) => format!("server:{}", server.id),
            Entry::Folder(folder, _) => format!("folder:{instance:?}:{}", folder.id),
        },
    );
    let section_class = if compact {
        "min-h-0 overflow-y-auto overflow-x-hidden"
    } else {
        "min-h-0 overflow-y-auto rounded-xl border border-zinc-800 bg-zinc-950/60 p-2"
    };
    rsx! {
        section { class: section_class,
            p { class: if compact { "mb-2 text-center text-[10px] text-zinc-400" } else { "mb-2 text-xs text-zinc-400" }, if compact { "Офлайн" } else { "Сохранённые серверы · офлайн" } }
            div { class: "server-layout-flow", "data-open": "{loading}", "aria-hidden": !loading,
                div { class: "server-layout-flow-clip", p { role: "status", class: "text-center text-xs text-zinc-400", "Загружаем сохранённые серверы…" } }
            }
            div { class: "server-layout-flow", "data-open": "{!loading && empty}", "aria-hidden": loading || !empty,
                div { class: "server-layout-flow-clip", p { class: if compact { "text-center text-[10px] text-zinc-500" } else { "text-xs text-zinc-500" }, title: "Подключись к интернету, чтобы загрузить серверы.", if compact { "Нет серверов" } else { "Подключись к интернету, чтобы загрузить серверы." } } }
            }
            div { class: if compact { "flex flex-col items-center" } else { "flex flex-wrap items-start gap-x-2" },
                for ((instance, entry), present) in rows {
                    match entry {
                        Entry::Server(server) => rsx! {
                            div { key: "server:{server.id}", class: "server-layout-item w-12", "data-present": "{present}", "aria-hidden": !present,
                                div { class: "server-layout-item-clip", {server_tile(server)} }
                            }
                        },
                        Entry::Folder(folder, members) => rsx! {
                            div { key: "folder:{instance:?}:{folder.id}", class: "server-layout-item w-12", "data-present": "{present}", "inert": (!present).then_some(""), "aria-hidden": !present,
                                div { class: "server-layout-item-clip",
                                    FolderView { user_id, present, instance_id: instance.expect("folder snapshot"), previews: members.iter().map(|server| (server.id.clone(), server.name.clone(), server.avatar_url.clone())).collect::<Vec<_>>(), folder,
                                        OfflineFolderMembers { members }
                                    }
                                }
                            }
                        },
                    }
                }
            }
        }
    }
}

/// Отображает сохранённые метаданные сервера без сетевых команд.
pub(super) fn server_tile(server: CachedServer) -> Element {
    rsx! {
        div { class: "flex size-12 items-center justify-center rounded-2xl border border-zinc-800 bg-zinc-900 text-zinc-300", title: "{server.name}", "aria-label": "{server.name}",
            ServerAvatar { name: server.name.clone(), avatar_url: server.avatar_url, class: "flex h-full w-full items-center justify-center overflow-hidden rounded-2xl text-sm font-semibold".to_owned() }
        }
    }
}
