//! Персональный список серверов и папок, не владеющий метаданными каталога.

use super::{
    create_folder_modal::CreateFolderModal,
    folder_dialog::{DialogKind, FolderDialog},
    folder_view::FolderView,
    interaction::{HoverTarget, Interaction, MenuAction, MenuEntity, MenuTarget},
    ordering,
    projection::{self, Entry},
    rail_server::RailServer,
    sort_menu::SortMenu,
    state::use_layout,
};
use cheenhub_contracts::{
    rest::ServerSummary,
    server_layout::{LayoutOperation, ServerRef, SidebarItem},
};
use dioxus::prelude::*;
use uuid::Uuid;

/// Рендерит подтверждённую или оптимистичную конфигурацию текущего аккаунта.
#[component]
pub(crate) fn ServerLayoutList(
    servers: Vec<ServerSummary>,
    /// Отметка начала последней успешной загрузки каталога.
    catalog_observation: Option<super::catalog_cache::CatalogObservation>,
    active_server_id: Option<String>,
    connected_server_id: Option<String>,
    visible: bool,
    /// Показывает только локальные метаданные без возможности сетевых действий.
    offline: bool,
    on_select_server: EventHandler<String>,
    on_refresh_catalog: EventHandler<()>,
) -> Element {
    let state = use_layout(on_refresh_catalog);
    let mut viewport = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let touch = super::touch::use_touch(viewport);
    let user_id = Uuid::parse_str(
        &use_context::<crate::features::app::current_user::CurrentUserContext>()
            .require_user()
            .id,
    )
    .expect("authenticated user UUID");
    let cache_allowed =
        offline && crate::features::auth::offline_identity::cached_user_id() == Some(user_id);
    let preview = use_resource(use_reactive!(
        |cache_allowed, user_id, catalog_observation| {
            let _ = catalog_observation;
            let _ = (state.confirmed_changed_at)();
            async move {
                let loaded = if cache_allowed {
                    super::cache::load_preview_async(user_id).await
                } else {
                    None
                };
                (cache_allowed, user_id, loaded)
            }
        }
    ));
    let (cache_ready, cached) = {
        let result = preview.read();
        match result.as_ref() {
            Some((true, owner, loaded)) if cache_allowed && *owner == user_id => {
                (true, loaded.clone())
            }
            _ => (false, None),
        }
    };
    let cache_loading = cache_allowed && !cache_ready;
    let servers = cached
        .as_ref()
        .map(|preview| {
            preview
                .catalog
                .iter()
                .map(|server| ServerSummary {
                    id: server.id.clone(),
                    name: server.name.clone(),
                    avatar_url: server.avatar_url.clone(),
                    is_owner: false,
                    is_member: false,
                    roles: Vec::new(),
                    member_role_ids: Vec::new(),
                })
                .collect()
        })
        .unwrap_or(servers);
    let mut menu = use_signal(|| None::<MenuTarget>);
    let mut dragged = use_signal(|| None::<MenuEntity>);
    let mut drag_epoch = use_signal(|| 0_u64);
    let mut hover = use_signal(|| None::<HoverTarget>);
    let mut hover_epoch = use_signal(|| 0_u64);
    let mut scroll_pointer = use_signal(|| None::<super::auto_scroll::ScrollPointer>);
    super::auto_scroll::use_auto_scroll(dragged, drag_epoch, viewport, scroll_pointer);
    let mut create_anchor = use_signal(|| None::<ServerRef>);
    let mut dialog = use_signal(|| None::<(Uuid, DialogKind)>);
    super::focus::use_overlay_focus(touch, viewport, menu, dialog, create_anchor, state.pending);
    let confirmed = (state.confirmed)();
    let optimistic = (state.optimistic)();
    let error = (state.error)();
    let loading = (state.loading)();
    let pending = (state.pending)();
    let subscription_error = (state.subscription_error)();
    let subscribed = (state.ready)();
    let syncing = loading || pending || (!subscribed && subscription_error.is_none());
    let mut show_subscription_error = use_signal(|| false);
    let ready = (state.ready)() && (state.synced)();
    let snapshot = if offline {
        confirmed.as_ref().or_else(|| {
            cached
                .as_ref()
                .and_then(|preview| preview.snapshot.as_ref())
        })
    } else {
        optimistic.as_ref().or(confirmed.as_ref())
    };
    let enabled = visible
        && !offline
        && ready
        && !loading
        && !pending
        && error.is_none()
        && confirmed.as_ref().is_some_and(ordering::has_layout_actions);
    let layout_changed_at = (state.confirmed_changed_at)();
    let include_unordered = if let Some(preview) = cached.as_ref() {
        preview.include_unordered && preview.snapshot.as_ref() == snapshot
    } else {
        catalog_observation
            .is_some_and(|observation| observation.allows_unordered(layout_changed_at))
    };
    let entries = projection::project(servers.clone(), snapshot, include_unordered, |server| {
        server.id.as_str()
    });
    let mut last_revision = use_signal(|| {
        confirmed.as_ref().map(|snapshot| {
            (
                snapshot.instance_id,
                snapshot.generation,
                snapshot.layout.revision,
            )
        })
    });
    let toast = use_context::<crate::features::toast::ToastHandle>();
    use_effect(move || {
        let revision = (state.confirmed)().map(|snapshot| {
            (
                snapshot.instance_id,
                snapshot.generation,
                snapshot.layout.revision,
            )
        });
        let changed = *last_revision.peek() != revision;
        if changed {
            last_revision.set(revision);
        }
        if changed || !(state.ready)() || (state.loading)() || (state.error)().is_some() {
            if dragged.peek().is_some() && changed {
                toast.info("Порядок серверов изменился на другом устройстве.");
            }
            touch.cancel();
            menu.set(None);
            dragged.set(None);
            drag_epoch.with_mut(|value| *value = value.wrapping_add(1));
            hover.set(None);
            hover_epoch.with_mut(|value| *value = value.wrapping_add(1));
            create_anchor.set(None);
            dialog.set(None);
        }
    });
    let on_operation = EventHandler::new(move |operation: LayoutOperation| state.submit(operation));
    use super::motion::RowKey;
    let topology = entries
        .iter()
        .flat_map(|entry| match entry {
            Entry::Server(server) => RowKey::server(&server.id)
                .map(|key| (key, None))
                .into_iter()
                .collect::<Vec<_>>(),
            Entry::Folder(folder, members) => std::iter::once((RowKey::Folder(folder.id), None))
                .chain(members.iter().filter_map(|server| {
                    RowKey::server(&server.id).map(|key| (key, Some(folder.id)))
                }))
                .collect(),
        })
        .collect();
    let topology: Vec<(RowKey, Option<Uuid>)> = topology;
    let motion = super::motion::use_motion(
        touch,
        viewport,
        if visible { topology } else { Vec::new() },
        dragged,
    );
    let interaction = Interaction {
        enabled,
        touch,
        motion,
        menu,
        dragged,
        drag_epoch,
        hover,
        hover_epoch,
        on_operation,
    };
    super::touch_runtime::use_runtime(interaction, viewport, scroll_pointer);
    let available_ref = |server: &ServerSummary| {
        confirmed.as_ref().and_then(|snapshot| {
            ordering::reference(snapshot.instance_id, &server.id)
                .filter(|reference| snapshot.layout.contains_server(*reference))
        })
    };
    let opened = menu();
    let anchor = create_anchor();
    let candidates = confirmed
        .as_ref()
        .map(|snapshot| {
            servers
                .iter()
                .filter_map(|server| {
                    available_ref(server)
                        .filter(|reference| {
                            snapshot
                                .layout
                                .items
                                .contains(&SidebarItem::Server(*reference))
                        })
                        .map(|reference| (reference, server.name.clone()))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let menu_data = opened
        .zip(confirmed.as_ref())
        .filter(|_| enabled)
        .map(|(target, snapshot)| {
            let commands = match target.entity {
                MenuEntity::Server(server) => ordering::menu_commands(snapshot, server),
                MenuEntity::Folder(folder_id) => ordering::folder_commands(snapshot, folder_id),
            };
            (target, commands)
        });
    let menu_layer = super::presence::use_presence(menu_data);
    let dialog_data = dialog().filter(|_| enabled).and_then(|(id, kind)| {
        confirmed
            .as_ref()?
            .layout
            .folder(id)
            .cloned()
            .map(|folder| (folder, kind))
    });
    let dialog_layer = super::presence::use_presence(dialog_data);
    let create_layer = super::presence::use_presence(
        anchor
            .filter(|_| enabled)
            .map(|anchor| (anchor, candidates)),
    );
    let empty_retry = visible && !offline && entries.is_empty() && !servers.is_empty() && !loading;
    let rows =
        super::presence::use_rows(
            if visible { entries } else { Vec::new() },
            |entry| match entry {
                Entry::Server(server) => format!("server:{}", server.id),
                Entry::Folder(folder, _) => format!("folder:{}", folder.id),
            },
        );
    let drag_layer = super::presence::use_presence(
        (touch.gesture)()
            .filter(|gesture| gesture.phase == super::touch::Phase::Drag)
            .map(|gesture| (gesture.source, gesture.point)),
    );
    let subscription_layer =
        super::presence::use_presence(subscription_error.filter(|_| visible && !offline));
    let error_layer = super::presence::use_presence(error.filter(|_| visible && !offline));
    let flights = motion.flights();
    let subscription_popup =
        super::presence::use_presence(subscription_layer.as_ref().and_then(|(message, open)| {
            (*open && show_subscription_error()).then(|| message.clone())
        }));
    rsx! {
        div { class: "server-layout-rows relative min-h-0 overflow-y-auto pb-3", tabindex: "-1", "data-dragging": "{dragged().is_some()}", "data-visible": "{visible}", "inert": (!visible).then_some(""),
            onmounted: move |event| viewport.set(Some(event.data())),
            onpointermove: move |event| touch.update(interaction,&event),
            onpointerup: move |event| { scroll_pointer.set(None); touch.release(interaction,&event,viewport); },
            onpointercancel: move |event| { if touch.cancel_pointer(event.pointer_id()) { scroll_pointer.set(None); interaction.clear_drag(); } },
            onkeydown: move |event| { if event.key() == Key::Named(NamedKey::Escape) { touch.cancel(); interaction.clear_drag(); if menu.peek().is_some() { event.prevent_default(); event.stop_propagation(); interaction.dismiss_menu(); } } },
            ondragover: move |event| { if dragged.peek().is_some() { scroll_pointer.set(Some(super::auto_scroll::ScrollPointer::new(event.client_coordinates().y, *drag_epoch.peek()))); } },
            ondragend: move |_| scroll_pointer.set(None),
            div { class: "server-layout-sync", "data-open": "{visible && syncing && !offline}", role: "status", "aria-hidden": !(visible && syncing && !offline), "aria-label": "Синхронизация порядка серверов" }

            div { class: "server-layout-flow", "data-open": "{offline}", "inert": (!offline).then_some(""), "aria-hidden": !offline,
                div { class: "server-layout-flow-clip",
                    p { class: "mb-2 text-center text-[10px] text-zinc-400", "Офлайн" }
                    div { class: "server-layout-flow", "data-open": "{cache_loading}", "aria-hidden": !cache_loading,
                        div { class: "server-layout-flow-clip", p { role: "status", class: "text-center text-[10px] text-zinc-400", "Загрузка…" } }
                    }
                    div { class: "server-layout-flow", "data-open": "{servers.is_empty() && !cache_loading}", "aria-hidden": !servers.is_empty() || cache_loading,
                        div { class: "server-layout-flow-clip", p { class: "text-center text-[10px] text-zinc-500", "Нет серверов" } }
                    }
                }
            }
            div { class: "server-layout-flow", "data-open": "{empty_retry}", "inert": (!empty_retry).then_some(""), "aria-hidden": !empty_retry,
                div { class: "server-layout-flow-clip",
                    button { r#type: "button", disabled: !empty_retry, class: "mb-2 flex size-12 items-center justify-center rounded-xl border border-zinc-700 text-zinc-400", title: "Обновить список серверов", "aria-label": "Обновить список серверов", onclick: move |_| { on_refresh_catalog.call(()); state.retry(); }, "↻" }
                }
            }
            for (entry, present) in rows {
                match entry {
                    Entry::Server(server) => rsx! {
                        div { key: "server:{server.id}", class: "server-layout-item", "data-present": "{present}", "inert": (!present).then_some(""), "aria-hidden": !present,
                            div { class: "server-layout-item-clip",
                                RailServer { selectable: !offline, present, reference: available_ref(&server), parent_folder: None, active: active_server_id.as_deref() == Some(server.id.as_str()), voice_connected: connected_server_id.as_deref() == Some(server.id.as_str()), server, interaction,on_select_server }
                            }
                        }
                    },
                    Entry::Folder(folder,members) => {
                        let folder_id = folder.id;
                        let folder_name = folder.name.clone();
                        let active_server = active_server_id.clone().filter(|id| members.iter().any(|server| &server.id == id));
                        let voice_connected = connected_server_id.as_ref().is_some_and(|id| members.iter().any(|server| &server.id == id));
                        let on_menu = (enabled && present).then(|| EventHandler::new(move |y| { menu.set(Some(MenuTarget { entity: MenuEntity::Folder(folder_id), name: folder_name.clone(), y })); }));
                        rsx! {
                        div { key: "folder:{folder.id}", class: "server-layout-item", "data-present": "{present}", "inert": (!present).then_some(""), "aria-hidden": !present,
                            div { class: "server-layout-item-clip",
                                FolderView { present, user_id, instance_id: snapshot.map(|snapshot| snapshot.instance_id).or_else(|| folder.servers.first().map(|reference| reference.instance_id)).expect("folder instance"), previews: members.iter().map(|server| (server.id.clone(),server.name.clone(),server.avatar_url.clone())).collect::<Vec<_>>(), folder, active_server, voice_connected, on_menu, interaction: Some(interaction),
                                    super::folder_members::FolderMembers { members: members.into_iter().map(|server| { let reference = available_ref(&server); (server, reference) }).collect::<Vec<_>>(), folder_id, present, selectable: !offline, active_server_id: active_server_id.clone(), connected_server_id: connected_server_id.clone(), interaction, on_select_server }
                                }
                            }
                        }
                        }
                    },
                }
            }
            for (key, flight) in flights {
                if let RowKey::Server(id) = key {
                    if let Some(server) = servers.iter().find(|server| Uuid::parse_str(&server.id).ok() == Some(id)) {
                        div { key: "{id}:{flight.batch}", class: "server-layout-flight", style: flight.style(), "aria-hidden": "true",
                            crate::features::app::components::server_avatar::ServerAvatar { name: server.name.clone(), avatar_url: server.avatar_url.clone(), class: "flex size-full items-center justify-center overflow-hidden rounded-[25%] bg-zinc-700 text-xs font-semibold text-zinc-200".to_owned() }
                        }
                    }
                }
            }
        }
        if let Some(((source, (x, y)), open)) = drag_layer {
            div { class: "pointer-events-none fixed z-[1050] size-12", style: "left: {x}px; top: {y}px; transform: translate(-50%, -50%);", "aria-hidden": "true",
                div { "data-open": "{open}", class: "server-layout-drag-preview flex size-12 items-center justify-center rounded-2xl border-2 border-accent bg-zinc-900/90 text-zinc-100 shadow-xl",
                    match source {
                        MenuEntity::Server(reference) => rsx! {
                            if let Some(server) = servers.iter().find(|server| Uuid::parse_str(&server.id).ok() == Some(reference.server_id)) {
                                crate::features::app::components::server_avatar::ServerAvatar { name: server.name.clone(), avatar_url: server.avatar_url.clone(), class: "flex size-full items-center justify-center overflow-hidden rounded-xl text-sm font-semibold".to_owned() }
                            }
                        },
                        MenuEntity::Folder(folder_id) => rsx! {
                            if let Some(folder) = snapshot.and_then(|snapshot| snapshot.layout.folder(folder_id)) {
                                div { class: "grid grid-cols-2 gap-0.5",
                                    for reference in folder.servers.iter().take(4) {
                                        if let Some(server) = servers.iter().find(|server| Uuid::parse_str(&server.id).ok() == Some(reference.server_id)) {
                                            crate::features::app::components::server_avatar::ServerAvatar { key: "{server.id}", name: server.name.clone(), avatar_url: server.avatar_url.clone(), class: "flex size-4 items-center justify-center overflow-hidden rounded-md bg-zinc-700 text-[8px]".to_owned() }
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
            }
        }
        if let Some((message, open)) = subscription_layer {
            div { class: "server-layout-flow relative shrink-0", "data-open": "{open}", "inert": (!open).then_some(""), "aria-hidden": !open,
                div { class: "server-layout-flow-clip",
                button { r#type: "button", disabled: !open, class: "mb-2 flex h-10 w-12 items-center justify-center rounded-xl border border-amber-500/30 text-amber-300", title: "{message}", "aria-label": "{message}", "aria-expanded": show_subscription_error(), onclick: move |_| show_subscription_error.set(!show_subscription_error()), "!" }
                if let Some((detail, shown)) = subscription_popup { div { role: "status", class: "server-layout-popover absolute left-full top-0 z-[100] ml-2 w-52 max-w-[calc(100vw-84px)] rounded-xl border border-zinc-700 bg-zinc-950 p-3 text-xs text-zinc-200 shadow-xl", "data-open": "{shown}", "inert": (!shown).then_some(""), "aria-hidden": !shown, "{detail}" } }
                }
            }
        }
        if let Some((message, open)) = error_layer {
            div { class: "server-layout-flow", "data-open": "{open}", "inert": (!open).then_some(""), "aria-hidden": !open,
                div { class: "server-layout-flow-clip",
                    button { r#type: "button", class: "mb-2 flex h-10 w-12 items-center justify-center rounded-xl border border-red-500/30 text-red-300 hover:bg-red-500/10", disabled: !open, title: "{message} Нажми, чтобы обновить порядок.", "aria-label": "{message} Обновить порядок серверов", onclick: move |_| state.retry(), "!" }
                }
            }
        }
        if let Some(((target, commands), open)) = menu_layer {
            div { class: "server-layout-menu-layer", "data-open": "{open}", "inert": (!open).then_some(""), "aria-hidden": !open,
                SortMenu { key: "{target.entity:?}", name: target.name, commands, y: target.y, open,
                    on_action: move |action| { if open && enabled { interaction.dismiss_menu(); match action { MenuAction::Apply(operation) => state.submit(operation), MenuAction::CreateFolder(anchor) => create_anchor.set(Some(anchor)), MenuAction::EditFolder(folder_id,kind) => dialog.set(Some((folder_id,kind))) } } },
                    on_close: move |_| { if open { interaction.dismiss_menu(); } },
                }
            }
        }
        if let Some(((folder,kind), open)) = dialog_layer {
            div { class: "server-layout-modal-layer", "data-open": "{open}", "inert": (!open).then_some(""), "aria-hidden": !open,
                FolderDialog { key: "{folder.id}:{kind:?}", folder, kind, open, on_apply: move |operation| { if open && enabled { dialog.set(None); state.submit(operation); } }, on_close: move |_| dialog.set(None) }
            }
        }
        if let Some(((anchor,candidates), open)) = create_layer {
            div { class: "server-layout-modal-layer", "data-open": "{open}", "inert": (!open).then_some(""), "aria-hidden": !open,
                CreateFolderModal { key: "{anchor.server_id}", anchor,candidates,open,on_create: move |operation| { if open && enabled { create_anchor.set(None); state.submit(operation); } },on_close: move |_| create_anchor.set(None) }
            }
        }
    }
}
