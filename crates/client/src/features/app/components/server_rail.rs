//! Server rail component for the authenticated app.

use cheenhub_contracts::rest::ServerSummary;
use dioxus::prelude::*;
use dioxus_sdk_storage::{LocalStorage, use_storage};

use crate::features::landing::components::logo_icon::LogoIcon;
use crate::features::voice_chat::{VoiceConnectionHandle, VoiceRoomTargetKind};

use super::server_list_error::ServerListError;
use super::voice_connected_badge::VoiceConnectedBadge;
use crate::features::landing::components::download_dropdown::DownloadDropdown;
use crate::features::server_layout::ServerLayoutList;

/// Renders the server switcher rail.
#[component]
pub(crate) fn ServerRail(
    servers: Vec<ServerSummary>,
    /// Отметка начала последней успешной загрузки каталога.
    catalog_observation: Option<crate::features::server_layout::CatalogObservation>,
    active_server_id: Option<String>,
    social_active: bool,
    host_settings_active: bool,
    host_access_loading: bool,
    host_access_error: Option<String>,
    is_host_owner: bool,
    is_loading: bool,
    status: String,
    /// Повторяет запрос списка серверов после ошибки загрузки.
    on_retry_servers: EventHandler<()>,
    download_menu_open: Signal<bool>,
    on_select_server: EventHandler<String>,
    on_open_social: EventHandler<()>,
    on_open_host_settings: EventHandler<()>,
    on_retry_host_access: EventHandler<()>,
    on_add_server: EventHandler<()>,
) -> Element {
    let voice = use_context::<VoiceConnectionHandle>();
    let connected_target = voice.state().connected_target();
    let direct_call_connected = connected_target
        .as_ref()
        .is_some_and(|target| target.kind == VoiceRoomTargetKind::DirectMessage);
    let connected_server_id = connected_target.and_then(|target| {
        (target.kind == VoiceRoomTargetKind::Server).then_some(target.server_id)
    });
    let mut show_load_error = use_signal(|| false);
    let mut show_empty_server_hint =
        use_storage::<LocalStorage, bool>("cheenhub.app.show_empty_server_hint".to_owned(), || {
            true
        });
    let offline = servers.is_empty() && !status.is_empty();
    let show_loading = servers.is_empty() && is_loading && !offline;
    let show_empty = servers.is_empty() && !is_loading && status.is_empty();
    let list_class = if !is_loading && servers.is_empty() {
        "space-y-2 overflow-visible pb-3"
    } else {
        "space-y-2 overflow-y-auto pb-3"
    };
    let logo_class = if social_active {
        "relative mb-4 flex h-12 w-12 items-center justify-center rounded-2xl border border-blue-400/35 bg-blue-500/15 text-blue-100 shadow-[0_0_0_1px_rgba(59,130,246,0.12)] transition-[background,border-color,color,transform,opacity] duration-150 hover:-translate-y-px"
    } else {
        "relative mb-4 flex h-12 w-12 items-center justify-center rounded-2xl border border-zinc-800 bg-zinc-100 text-zinc-950 transition-[background,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-blue-400/30 hover:bg-blue-50"
    };
    // Размытие фона не должно создавать containing block для fixed-слоёв списка.
    let rail_class = if download_menu_open() {
        "server-rail relative z-[1000] flex w-[76px] shrink-0 flex-col overflow-visible border-r border-zinc-800/80 p-3 before:pointer-events-none before:absolute before:inset-0 before:-z-10 before:bg-zinc-950/85 before:backdrop-blur-xl before:content-['']"
    } else {
        "server-rail relative z-[90] flex w-[76px] shrink-0 flex-col overflow-visible border-r border-zinc-800/80 p-3 before:pointer-events-none before:absolute before:inset-0 before:-z-10 before:bg-zinc-950/85 before:backdrop-blur-xl before:content-['']"
    };

    rsx! {
        aside {
            class: rail_class,
            onclick: move |_| {
                download_menu_open.set(false);
                show_load_error.set(false);
            },
            button {
                r#type: "button",
                class: logo_class,
                "aria-label": if direct_call_connected {
                    "Друзья и личные сообщения — активный голосовой звонок"
                } else {
                    "Друзья и личные сообщения"
                },
                title: if direct_call_connected {
                    "Активный голосовой звонок в личных сообщениях"
                } else {
                    "Друзья и личные сообщения"
                },
                onclick: move |_| on_open_social.call(()),
                LogoIcon { class_name: "h-7 w-7" }
                VoiceConnectedBadge { visible: direct_call_connected }
            }
            div { class: "server-layout-flow", "data-open": "{show_loading || show_empty}", "inert": (!(show_loading || show_empty)).then_some(""), "aria-hidden": !(show_loading || show_empty),
            div { class: "server-layout-flow-clip",
            div { class: list_class,
                div { class: "server-layout-flow", "data-open": "{show_loading}", "aria-hidden": !show_loading,
                    div { class: "server-layout-flow-clip",
                    div { class: "flex h-12 w-12 items-center justify-center rounded-2xl border border-zinc-800 bg-zinc-900/60 text-[11px] font-semibold text-zinc-500",
                        "…"
                    }
                    }
                }
                div { class: "server-layout-flow", "data-open": "{show_empty}", "inert": (!show_empty).then_some(""), "aria-hidden": !show_empty,
                    div { class: "server-layout-flow-clip relative",
                        button {
                            r#type: "button",
                            class: "flex h-12 w-12 items-center justify-center rounded-2xl border border-dashed border-accent/35 bg-accent/10 text-accent transition-[background,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-accent/55 hover:bg-accent/15",
                            "aria-label": "Создать первый сервер",
                            onclick: move |_| on_add_server.call(()),
                            svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "2", view_box: "0 0 24 24", "aria-hidden": "true",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M12 5v14m-7-7h14" }
                            }
                        }
                            div { "data-open": "{show_empty_server_hint() && show_empty}", "inert": (!(show_empty_server_hint() && show_empty)).then_some(""), "aria-hidden": !(show_empty_server_hint() && show_empty), class: "server-layout-popover pointer-events-none absolute left-[calc(100%+12px)] top-0 z-[80] w-[230px] rounded-xl border border-zinc-800 bg-zinc-950/95 py-2 pl-3 pr-10 text-left shadow-[0_16px_40px_rgba(0,0,0,.45)] backdrop-blur-xl",
                                p { class: "text-pretty text-[12px] font-semibold text-zinc-100", "Здесь появятся твои серверы" }
                                p { class: "mt-1 text-pretty text-[11px] leading-4 text-zinc-400", "Создай первый сервер для друзей или команды." }
                                button {
                                    r#type: "button",
                                    class: "pointer-events-auto absolute right-0 top-0 flex size-10 items-center justify-center rounded-xl text-zinc-500 transition-[background-color,color,scale] duration-150 ease-out hover:bg-white/5 hover:text-zinc-200 active:scale-[0.96] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/70",
                                    "aria-label": "Закрыть подсказку о серверах",
                                    onclick: move |_| {
                                        info!("dismissed empty server rail hint; saving preference");
                                        show_empty_server_hint.set(false);
                                    },
                                    svg { class: "size-4", fill: "none", stroke: "currentColor", stroke_width: "2", view_box: "0 0 24 24", "aria-hidden": "true",
                                        path { stroke_linecap: "round", stroke_linejoin: "round", d: "M6 6l12 12M18 6L6 18" }
                                    }
                                }
                            }
                    }
                }
            }
            }
            }
            ServerLayoutList {
                offline,
                visible: offline || !servers.is_empty() || (!is_loading && status.is_empty()),
                servers,
                catalog_observation,
                active_server_id,
                connected_server_id,
                on_refresh_catalog: on_retry_servers,
                on_select_server,
            }
            div { class: "server-layout-flow", "data-open": "{!status.is_empty()}", "inert": status.is_empty().then_some(""), "aria-hidden": status.is_empty(),
                div { class: "server-layout-flow-clip relative",
                div { class: "relative mt-2",
                    button {
                        r#type: "button",
                        class: "flex size-12 items-center justify-center rounded-2xl border border-red-500/30 bg-red-500/10 text-lg font-bold text-red-200 hover:bg-red-500/20 focus-visible:outline focus-visible:outline-2 focus-visible:outline-red-400/70",
                        "aria-label": "Не удалось загрузить серверы. Показать повторную попытку",
                        "aria-expanded": show_load_error(),
                        title: "Не удалось загрузить серверы",
                        onclick: move |event| { event.stop_propagation(); show_load_error.set(!show_load_error()); },
                        "!"
                    }
                        div {
                            "data-open": "{show_load_error() && !status.is_empty()}", "inert": (!(show_load_error() && !status.is_empty())).then_some(""), "aria-hidden": !(show_load_error() && !status.is_empty()),
                            class: "server-layout-popover absolute left-[calc(100%+12px)] top-0 z-[100] w-[min(280px,calc(100vw-100px))]",
                            onclick: move |event| event.stop_propagation(),
                            onkeydown: move |event| { if event.key() == Key::Named(NamedKey::Escape) { show_load_error.set(false); } },
                            ServerListError { is_loading, on_retry: on_retry_servers }
                        }
                    }
                }
            }
            div { class: "mt-auto border-t border-zinc-800/80 pt-3",
                button {
                    r#type: "button",
                    class: "flex h-12 w-12 items-center justify-center rounded-2xl border border-zinc-800 bg-zinc-900/80 text-zinc-400 transition-[background,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-accent/30 hover:bg-accent/10 hover:text-zinc-200",
                    "aria-label": "Добавить сервер",
                    onclick: move |_| on_add_server.call(()),
                    svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "2", view_box: "0 0 24 24",
                        path { stroke_linecap: "round", stroke_linejoin: "round", d: "M12 5v14m-7-7h14" }
                    }
                }
                if host_access_loading {
                    div {
                        class: "mt-2 flex h-12 w-12 animate-pulse motion-reduce:animate-none items-center justify-center rounded-2xl bg-zinc-900/70 shadow-[0_0_0_1px_rgba(255,255,255,0.06)]",
                        "aria-label": "Проверяем доступ к настройкам хоста"
                    }
                } else if let Some(error) = host_access_error {
                    button {
                        r#type: "button",
                        class: "mt-2 flex h-12 w-12 items-center justify-center rounded-2xl bg-red-500/10 text-sm font-bold text-red-200 shadow-[0_0_0_1px_rgba(248,113,113,0.2)] transition-[background-color,color,scale,box-shadow] duration-150 ease-out hover:bg-red-500/15 hover:shadow-[0_0_0_1px_rgba(248,113,113,0.32)] active:scale-[0.96] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-400/70",
                        "aria-label": "Не удалось проверить доступ к настройкам хоста. Нажми, чтобы повторить",
                        title: "{error}",
                        onclick: move |_| on_retry_host_access.call(()),
                        "!"
                    }
                } else if is_host_owner {
                    button {
                        r#type: "button",
                        class: if host_settings_active {
                            "relative mt-2 flex h-12 w-12 items-center justify-center rounded-2xl bg-blue-500 text-white shadow-[0_0_0_1px_rgba(96,165,250,0.35),0_10px_28px_rgba(59,130,246,0.2)] transition-[background-color,color,scale,box-shadow] duration-150 ease-out active:scale-[0.96] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-300/80"
                        } else {
                            "mt-2 flex h-12 w-12 items-center justify-center rounded-2xl bg-zinc-900/80 text-zinc-400 shadow-[0_0_0_1px_rgba(255,255,255,0.08)] transition-[background-color,color,scale,box-shadow] duration-150 ease-out hover:bg-blue-500/10 hover:text-blue-100 hover:shadow-[0_0_0_1px_rgba(96,165,250,0.25)] active:scale-[0.96] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-400/70"
                        },
                        "aria-label": "Настройки хоста",
                        title: "Настройки хоста",
                        onclick: move |_| on_open_host_settings.call(()),
                        if host_settings_active {
                            span { class: "absolute -left-3 h-7 w-1 rounded-r-full bg-blue-400" }
                        }
                        svg { class: "size-5", fill: "none", stroke: "currentColor", stroke_width: "2", view_box: "0 0 24 24", "aria-hidden": "true",
                            path { stroke_linecap: "round", stroke_linejoin: "round", d: "M12 15.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7Z" }
                            path { stroke_linecap: "round", stroke_linejoin: "round", d: "M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1-2.8 2.8-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21h-4v-.1a1.7 1.7 0 0 0-1-1.5 1.7 1.7 0 0 0-1.9.3l-.1.1L4.2 17l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3v-4h.1a1.7 1.7 0 0 0 1.5-1 1.7 1.7 0 0 0-.3-1.9L4.2 7 7 4.2l.1.1a1.7 1.7 0 0 0 1.9.3 1.7 1.7 0 0 0 1-1.5V3h4v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1L19.8 7l-.1.1a1.7 1.7 0 0 0-.3 1.9 1.7 1.7 0 0 0 1.5 1h.1v4h-.1a1.7 1.7 0 0 0-1.5 1Z" }
                        }
                    }
                }
                if cfg!(feature = "web") {
                    DownloadDropdown {
                        opens_up: false,
                        large: false,
                        compact: true,
                        opens_right: true,
                        external_open: Some(download_menu_open),
                    }
                }
            }
        }
    }
}
