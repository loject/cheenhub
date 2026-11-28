//! Main authenticated CheenHub application shell.

use cheenhub_contracts::rest::{ServerRoomKind, ServerRoomSummary, ServerSummary};
use dioxus::prelude::*;

use crate::Route;
use crate::features::app::active_room::ActiveRoomContext;
use crate::features::app::api;
use crate::features::app::workspace_route::{AppWorkspaceRoute, active_server_for_route};
use crate::features::host_settings::{
    HostDashboardPage, HostEmailSettingsPage, HostLogsPage, HostOwnersPage, HostSystemSettingsPage,
    api as host_settings_api,
};
use crate::features::server_registry::use_server_registry;
use crate::features::social::SocialPage;
use crate::features::user_settings::UserSettingsScope;

use super::add_server_modal::AddServerModal;
/// Тип комнаты для атрибута раскладки.
pub(crate) use super::app_shell_state::room_kind_attr;
use super::app_shell_state::{
    default_server_shell_state, saved_server_shell_state, upsert_server_shell_state,
};
use super::create_server_modal::CreateServerModal;
use super::invite_link_modal::InviteLinkModal;
use super::server_catalog_panel::ServerCatalogPanel;
use super::server_instance::ServerInstance;
use super::server_leave_modal::ServerLeaveModal;
use super::server_rail::ServerRail;

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveRoom {
    pub(crate) id: String,
    pub(crate) kind: ServerRoomKind,
    pub(crate) name: String,
    pub(crate) can_write: bool,
}

impl ActiveRoom {
    /// Собирает активную комнату из серверной сводки комнаты.
    pub(crate) fn from_summary(summary: &ServerRoomSummary) -> Self {
        Self {
            id: summary.id.clone(),
            kind: summary.kind,
            name: summary.name.clone(),
            can_write: summary.can_write,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ServerShellState {
    pub(crate) chat_open: bool,
    pub(crate) room_kind: &'static str,
}

#[derive(Clone, PartialEq)]
pub(crate) enum AppModal {
    /// Подтверждение выхода с указанного сервера.
    LeaveServer {
        /// Идентификатор сервера для команды выхода.
        server_id: String,
        /// Название сервера в подтверждении.
        server_name: String,
    },
    InviteLink {
        server_id: String,
        server_name: String,
    },
}

/// Renders the static room UI shell.
#[component]
pub(crate) fn AppShell() -> Element {
    let navigator = use_navigator();
    let route = use_route::<Route>();
    let host_dashboard_active = matches!(route, Route::AppHostSettings {});
    let host_email_settings_active = matches!(route, Route::AppHostEmailSettings { .. });
    let host_logs_active = matches!(route, Route::AppHostLogs {});
    let host_system_settings_active = matches!(route, Route::AppHostSystemSettings {});
    let host_owners_active = matches!(route, Route::AppHostOwners {});
    let host_settings_active = host_dashboard_active
        || host_system_settings_active
        || host_owners_active
        || host_email_settings_active
        || host_logs_active;
    let workspace = AppWorkspaceRoute::from_route(&route).unwrap_or(AppWorkspaceRoute::Friends);
    let servers = use_server_registry();
    let layout_user = use_context::<crate::features::app::current_user::CurrentUserContext>();
    use_context_provider(move || servers);
    let selection_router = router();
    let active_server_id =
        use_memo(move || active_server_for_route(&selection_router.current::<Route>()));
    let mut server_load_attempt = use_signal(|| 0_u32);
    let mut completed_server_load_attempt = use_signal(|| None::<u32>);
    let loaded_servers = use_memo(move || completed_server_load_attempt().is_some());
    let is_loading_servers =
        use_memo(move || completed_server_load_attempt() != Some(server_load_attempt()));
    let mut retried_server_route = use_signal(|| None::<String>);
    let mut server_status = use_signal(String::new);
    let mut catalog_retry_delay = use_signal(|| 1_000_u32);
    let mut catalog_observation =
        use_signal(|| None::<crate::features::server_layout::CatalogObservation>);
    let mut is_add_server_open = use_signal(|| false);
    let mut is_create_server_open = use_signal(|| false);
    let mut is_user_settings_open = use_signal(|| false);
    let mut download_menu_open = use_signal(|| false);
    let mut shell_state = use_signal(default_server_shell_state);
    let mut shell_state_by_server = use_signal(Vec::<(String, ServerShellState)>::new);
    let mut app_modal = use_signal(|| None::<AppModal>);
    let catalog_loading = is_loading_servers();
    let show_empty_servers = loaded_servers()
        && !catalog_loading
        && servers.list().is_empty()
        && server_status().is_empty();
    let social_workspace_active = !host_settings_active && workspace.is_social();
    let mut host_access_resource = use_resource(host_settings_api::load_access);
    let host_access_result = host_access_resource.read().clone();
    let host_access_loading = host_access_result.is_none();
    let host_access_error = match &host_access_result {
        Some(Err(error)) => Some(error.clone()),
        _ => None,
    };
    let is_host_owner = matches!(
        host_access_result,
        Some(Ok(access)) if access.is_host_owner
    );
    let active_room = use_context::<ActiveRoomContext>();

    // Синхронизируем активную комнату и активный DM-диалог с маршрутом.
    // Маршрут читается внутри эффекта: иначе `use_effect` не подписывается на
    // роутер, эффект выполняется один раз при монтировании, а активный диалог
    // остаётся устаревшим. Из-за этого Android не подавляет уведомления
    // открытого диалога и не снимает его при переходе из push.
    let workspace_router = router();
    use_effect(move || {
        let workspace = AppWorkspaceRoute::from_route(&workspace_router.current::<Route>())
            .unwrap_or(AppWorkspaceRoute::Friends);
        active_room.set(workspace.room_id().map(ToOwned::to_owned));
        active_room.set_conversation_id(workspace.conversation_id().map(ToOwned::to_owned));
    });

    use_resource(move || {
        let attempt = server_load_attempt();
        async move {
            let user_id = layout_user.require_user().id;
            let observation = crate::features::server_layout::begin_catalog_load(&user_id).await;
            if *server_load_attempt.peek() != attempt {
                return;
            }
            debug!(attempt, "loading available app servers");
            let registry_generation = servers.catalog_generation();
            let result = api::list_servers(&user_id).await;
            if *server_load_attempt.peek() != attempt {
                debug!(attempt, "discarded superseded server catalog response");
                return;
            }
            match result {
                Ok(next_servers) => {
                    if !servers.replace_if_current(registry_generation, &next_servers) {
                        debug!(
                            attempt,
                            registry_generation,
                            "server registry changed during catalog load; retrying"
                        );
                        server_load_attempt.with_mut(|value| *value = value.saturating_add(1));
                        return;
                    }
                    info!(
                        attempt,
                        server_count = next_servers.len(),
                        "available app servers loaded"
                    );
                    catalog_retry_delay.set(1_000);
                    catalog_observation.set(Some(observation));
                    server_status.set(String::new());
                    retried_server_route.set(None);
                    completed_server_load_attempt.set(Some(attempt));
                    crate::features::server_layout::save_catalog(
                        &user_id,
                        &next_servers,
                        observation,
                    )
                    .await;
                    return;
                }
                Err(error) => {
                    warn!(attempt, %error, "failed to load available app servers");
                    server_status.set(error);
                }
            }
            completed_server_load_attempt.set(Some(attempt));
            if !server_status.peek().is_empty() {
                let delay = *catalog_retry_delay.peek();
                catalog_retry_delay.set((delay * 2).min(15_000));
                crate::features::runtime::sleep_ms(delay).await;
                if *server_load_attempt.peek() == attempt && !server_status.peek().is_empty() {
                    debug!(attempt, delay, "retrying failed server catalog load");
                    server_load_attempt.with_mut(|value| *value = value.saturating_add(1));
                }
            }
        }
    });

    let retry_router = router();
    use_effect(move || {
        let Some(server_id) = active_server_for_route(&retry_router.current::<Route>()) else {
            if retried_server_route().is_some() {
                retried_server_route.set(None);
            }
            return;
        };

        if is_loading_servers() || server_status().is_empty() {
            return;
        }

        if servers
            .list()
            .iter()
            .any(|server| server.id.as_str() == server_id.as_str())
        {
            return;
        }

        if retried_server_route().as_deref() == Some(server_id.as_str()) {
            return;
        }

        info!(
            %server_id,
            "retrying app server list load after opening server workspace"
        );
        retried_server_route.set(Some(server_id));
        server_load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));
    });

    use_effect(move || {
        if completed_server_load_attempt() != Some(server_load_attempt()) {
            return;
        }

        if !server_status().is_empty() {
            return;
        }

        let Some(server_id) = active_server_id() else {
            return;
        };

        if servers
            .list()
            .iter()
            .any(|server| server.id.as_str() == server_id.as_str())
        {
            return;
        }

        warn!(
            %server_id,
            "saved app workspace references unavailable server; opening friends"
        );
        navigator.replace(Route::AppFriends {});
    });

    let remove_server = use_callback(move |removed_server_id: String| {
        info!(
            server_id = %removed_server_id,
            "server left the app server list"
        );
        servers.remove(&removed_server_id);
        server_load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));

        let mut next_states = shell_state_by_server();
        next_states.retain(|(server_id, _)| server_id != &removed_server_id);
        shell_state_by_server.set(next_states.clone());

        let next_active_server_id = active_server_id()
            .as_ref()
            .filter(|server_id| server_id.as_str() != removed_server_id.as_str())
            .cloned();
        let next_shell_state = next_active_server_id
            .as_deref()
            .and_then(|server_id| saved_server_shell_state(&next_states, server_id))
            .unwrap_or_else(default_server_shell_state);

        shell_state.set(next_shell_state);
        if active_server_id().as_deref() == Some(removed_server_id.as_str()) {
            navigator.replace(Route::AppFriends {});
        }
        app_modal.set(None);
    });

    rsx! {
        main {
            id: "app-shell",
            "data-chat-open": if shell_state().chat_open { "true" } else { "false" },
            "data-room-kind": shell_state().room_kind,
            class: "grid-bg relative flex h-screen min-h-0 w-full overflow-hidden bg-zinc-950 text-zinc-100 selection:bg-zinc-700/40",
            ServerRail {
                servers: servers.list(),
                catalog_observation: catalog_observation(),
                active_server_id: active_server_id(),
                social_active: social_workspace_active,
                host_settings_active,
                host_access_loading,
                host_access_error,
                is_host_owner,
                is_loading: catalog_loading,
                status: server_status(),
                on_retry_servers: move |_| {
                    debug!("refreshing available server list");
                    server_load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));
                },
                download_menu_open,
                on_select_server: move |server_id: String| {
                    info!(%server_id, "switching app shell to server workspace");
                    let next_shell_state =
                        saved_server_shell_state(&shell_state_by_server(), &server_id)
                            .unwrap_or_else(default_server_shell_state);
                    shell_state.set(next_shell_state);
                    navigator.push(Route::AppServer { server_id });
                },
                on_open_social: move |_| {
                    info!("switching app shell to social workspace");
                    navigator.push(Route::AppFriends {});
                },
                on_open_host_settings: move |_| {
                    info!("switching app shell to host dashboard workspace");
                    navigator.push(Route::AppHostSettings {});
                },
                on_retry_host_access: move |_| {
                    info!("retrying host settings access load");
                    host_access_resource.restart();
                },
                on_add_server: move |_| is_add_server_open.set(true),
            }
            if host_dashboard_active {
                HostDashboardPage {}
            } else if host_system_settings_active {
                HostSystemSettingsPage {}
            } else if host_owners_active {
                HostOwnersPage {}
            } else if host_email_settings_active {
                HostEmailSettingsPage {}
            } else if host_logs_active {
                HostLogsPage {}
            } else if social_workspace_active {
                SocialPage {
                    on_open_user_settings: move |_| {
                        info!("opening user settings from social workspace");
                        is_user_settings_open.set(true);
                    },
                }
            }
            ServerCatalogPanel {
                visible: !host_settings_active && !social_workspace_active && servers.list().is_empty(),
                empty: show_empty_servers,
                failed: !server_status().is_empty(),
                loading: is_loading_servers(),
                on_retry: move |_| {
                    if !is_loading_servers() {
                        info!("retrying server list from workspace error");
                        server_load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));
                    }
                },
                on_create: move |_| is_add_server_open.set(true),
            }
            if !host_settings_active && !social_workspace_active && !show_empty_servers {
                for server in servers.list() {
                    ServerInstance {
                        key: "{server.id}",
                        active: !host_settings_active && !social_workspace_active
                            && active_server_id().as_deref() == Some(server.id.as_str()),
                        server,
                        on_state_change: move |(server_id, next_state): (String, ServerShellState)| {
                            let mut next_states = shell_state_by_server();
                            upsert_server_shell_state(&mut next_states, server_id.clone(), next_state);
                            shell_state_by_server.set(next_states);

                            if active_server_id().as_deref() == Some(server_id.as_str()) {
                                shell_state.set(next_state);
                            }
                        },
                        on_open_modal: move |modal: AppModal| app_modal.set(Some(modal)),
                        on_server_removed: remove_server,
                        on_server_updated: move |server: ServerSummary| {
                            servers.upsert(server);
                            server_load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));
                        },
                        on_open_user_settings: move |_| {
                            info!("opening user settings from server workspace");
                            is_user_settings_open.set(true);
                        },
                    }
                }
            }
            if download_menu_open() {
                div {
                    class: "fixed inset-0 z-[999] cursor-default",
                    "aria-label": "Закрыть меню загрузки",
                    onclick: move |_| download_menu_open.set(false),
                }
            }
            if is_add_server_open() {
                AddServerModal {
                    on_close: move |_| is_add_server_open.set(false),
                    on_create_server: move |_| {
                        is_add_server_open.set(false);
                        is_create_server_open.set(true);
                    },
                    on_joined_server: move |server: ServerSummary| {
                        shell_state.set(default_server_shell_state());
                        let server_id = server.id.clone();
                        servers.upsert(server);
                        server_load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));
                        is_add_server_open.set(false);
                        navigator.push(Route::AppServer { server_id });
                    },
                }
            }
            if is_create_server_open() {
                CreateServerModal {
                    on_close: move |_| is_create_server_open.set(false),
                    on_created: move |server: ServerSummary| {
                        shell_state.set(default_server_shell_state());
                        let server_id = server.id.clone();
                        servers.upsert(server);
                        server_load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));
                        navigator.push(Route::AppServer { server_id });
                    },
                }
            }
            if let Some(AppModal::LeaveServer { server_id, server_name }) = app_modal() {
                ServerLeaveModal {
                    key: "{server_id}",
                    server_id,
                    server_name,
                    on_close: move |_| app_modal.set(None),
                    on_left: move |id| remove_server.call(id),
                }
            }
            if let Some(AppModal::InviteLink { server_id, server_name }) = app_modal() {
                InviteLinkModal {
                    server_id,
                    server_name,
                    on_close: move |_| app_modal.set(None),
                }
            }
            if is_user_settings_open() {
                UserSettingsScope {
                    on_close: move |_| {
                        info!("closing user settings");
                        is_user_settings_open.set(false);
                    },
                }
            }
        }
    }
}
