//! Компонент кнопки серверной панели.

use cheenhub_contracts::rest::ServerSummary;
use dioxus::prelude::*;

use super::server_avatar::ServerAvatar;
use super::voice_connected_badge::VoiceConnectedBadge;

/// Рендерит кнопку переключения серверов.
#[component]
pub(crate) fn ServerRailButton(
    server: ServerSummary,
    active: bool,
    /// Исключает выбор сервера в локальном read-only представлении.
    disabled: bool,
    voice_connected: bool,
    on_select_server: EventHandler<String>,
    /// Позволяет владельцу списка получить кнопку для восстановления фокуса.
    onmounted: Option<EventHandler<MountedEvent>>,
) -> Element {
    let button_class = if active {
        "transition-[background,border-color,color,transform,opacity] duration-150 hover:-translate-y-px relative flex h-12 w-12 items-center justify-center rounded-2xl border border-accent/40 bg-accent text-sm font-semibold text-white"
    } else {
        "transition-[background,border-color,color,transform,opacity] duration-150 hover:-translate-y-px relative flex h-12 w-12 items-center justify-center rounded-2xl border border-zinc-800 bg-zinc-900/80 text-sm font-semibold text-zinc-300 hover:border-zinc-700 hover:bg-zinc-800"
    };
    let server_id = server.id.clone();
    let accessible_label = if voice_connected {
        format!("{} — активное голосовое подключение", server.name)
    } else {
        server.name.clone()
    };

    rsx! {
        button {
            r#type: "button",
            class: button_class,
            disabled,
            "aria-label": accessible_label.clone(),
            title: accessible_label,
            onmounted: move |event| { if let Some(handler) = onmounted { handler.call(event); } },
            onclick: move |_| on_select_server.call(server_id.clone()),
            span { class: "server-layout-selection absolute -left-3 h-7 w-1 rounded-r-full bg-accent", "data-selected": "{active}", "aria-hidden": "true" }
            ServerAvatar {
                name: server.name.clone(),
                avatar_url: server.avatar_url.clone(),
                class: "server-layout-server-avatar flex h-full w-full items-center justify-center overflow-hidden rounded-2xl text-sm font-semibold".to_owned(),
            }
            VoiceConnectedBadge { visible: voice_connected }
        }
    }
}
