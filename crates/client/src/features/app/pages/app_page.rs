//! Страница оболочки аутентифицированного приложения.

use dioxus::prelude::*;
use futures_util::future::{Either, select};
use std::{future::Future, pin::pin, time::Duration};

use crate::Route;
use crate::features::app::active_room::ActiveRoomContext;
use crate::features::app::components::app_shell::AppShell;
use crate::features::app::components::chat_image_viewer::ChatImageViewerProvider;
use crate::features::app::current_user::CurrentUserContext;
use crate::features::app::workspace_route::AppWorkspaceRoute;
use crate::features::app::workspace_route_storage;
use crate::features::app::workspace_start_route;
use crate::features::audio_playback::AudioPlaybackProvider;
use crate::features::auth::{SessionEnd, TokenRefresher, api};
use crate::features::camera::CameraProvider;
use crate::features::microphone::MicrophoneProvider;
use crate::features::notifications::NotificationsProvider;
use crate::features::realtime::RealtimeProvider;
use crate::features::runtime::{sleep_ms, sleep_request_timeout};
use crate::features::screen_share::ScreenShareProvider;
use crate::features::toast::ToastHandle;
use crate::features::voice_chat::VoiceConnectionProvider;

const PROFILE_DEADLINE: Duration = Duration::from_secs(15);

#[cfg(test)]
mod tests;

async fn load_profile_with_deadline<T>(
    profile: impl Future<Output = T>,
    deadline: impl Future<Output = ()>,
    on_deadline: impl FnOnce(),
) -> T {
    match select(pin!(profile), pin!(deadline)).await {
        Either::Left((result, _)) => result,
        Either::Right(((), profile)) => {
            on_deadline();
            // Ответ с ротированными токенами всё ещё нужен auth-хранилищу.
            profile.await
        }
    }
}

/// Рендерит домашнюю страницу вошедшего в систему приложения.
#[component]
pub(crate) fn AppPage() -> Element {
    crate::features::developer_mode::use_developer_mode_provider();
    let navigator = use_navigator();
    let toast = use_context::<ToastHandle>();
    let workspace_router = router();
    let user = use_signal(|| None);
    let mut loading_profile = use_signal(|| false);
    let mut startup_present = use_signal(|| true);
    let mut show_offline_preview = use_signal(|| false);
    let profile_error = use_signal(|| None::<String>);
    let mut load_attempt = use_signal(|| 0_u32);
    let mut started_attempt = use_signal(|| None::<u32>);
    let mut saved_workspace_route = use_signal(|| None::<(String, String)>);
    let current_user_context = CurrentUserContext::new(user);
    use_context_provider(move || current_user_context);
    // Контекст активной комнаты для фильтрации уведомлений.
    let active_room_id = use_signal(|| None::<String>);
    let active_conversation_id = use_signal(|| None::<String>);
    let active_room_context = ActiveRoomContext::new(active_room_id, active_conversation_id);
    use_context_provider(move || active_room_context);

    use_effect(move || {
        if !api::has_tokens() {
            info!("redirecting unauthenticated app route to login");
            navigator.replace(Route::Login {
                password_reset: None,
            });
            return;
        }
        if user().is_some() || loading_profile() {
            return;
        }

        let attempt = load_attempt();
        if started_attempt() == Some(attempt) {
            return;
        }

        started_attempt.set(Some(attempt));
        loading_profile.set(true);

        spawn(async move {
            let profile = load_profile_with_deadline(
                api::current_user(),
                sleep_request_timeout(PROFILE_DEADLINE),
                move || {
                    warn!(
                        attempt,
                        "profile startup deadline reached; showing offline preview"
                    );
                    show_offline_preview.set(true);
                },
            )
            .await;
            match profile {
                Ok(current_user) => {
                    let mut user = user;
                    let mut profile_error = profile_error;
                    let mut loading_profile = loading_profile;
                    info!("current user loaded for authenticated app");
                    user.set(Some(current_user));
                    profile_error.set(None);
                    loading_profile.set(false);
                }
                Err(error) if api::has_tokens() => {
                    let mut profile_error = profile_error;
                    let mut loading_profile = loading_profile;
                    let mut load_attempt = load_attempt;
                    warn!(%error, "current user load deferred while saved session remains available");
                    profile_error.set(Some(error));
                    loading_profile.set(false);
                    sleep_ms(5_000).await;
                    load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));
                }
                Err(error) => {
                    warn!("current user load failed; redirecting to login: {error}");
                    toast.session_error(error);
                    let _ = navigator.replace(Route::Login {
                        password_reset: None,
                    });
                }
            }
        });
    });

    use_effect(move || {
        let Some(current_user) = user() else {
            return;
        };

        let route = workspace_router.current::<Route>();
        match route.clone() {
            Route::AppHome {} => {
                let saved_route = workspace_route_storage::load(&current_user.id);
                let next_route = workspace_start_route::resolve(saved_route);
                info!(
                    route = %next_route,
                    "restoring authenticated app workspace route"
                );
                navigator.replace(next_route);
            }
            _ if AppWorkspaceRoute::from_route(&route).is_some() => {
                let route_text = route.to_string();
                let saved_route_key = (current_user.id.clone(), route_text.clone());
                if saved_workspace_route() == Some(saved_route_key.clone()) {
                    return;
                }

                debug!(
                    user_id = %current_user.id,
                    route = %route_text,
                    "saving authenticated app workspace route"
                );
                workspace_route_storage::save(&current_user.id, &route);
                saved_workspace_route.set(Some(saved_route_key));
            }
            _ => {}
        }
    });

    let startup_open = user().is_none();
    use_effect(move || {
        if profile_error().is_some() && !*show_offline_preview.peek() {
            debug!("enabling offline server preview after profile load failure");
            show_offline_preview.set(true);
        }
        if user().is_some() && *startup_present.peek() {
            spawn(async move {
                sleep_ms(200).await;
                if user.peek().is_some() {
                    startup_present.set(false);
                }
            });
        }
    });
    let startup = if startup_present() {
        let offline = show_offline_preview() || profile_error().is_some();
        let retrying = loading_profile();
        let expected_user_id = user().map(|user| user.id);
        rsx! {
            div { class: "server-layout-startup fixed inset-0 z-[1200] grid place-items-center overflow-y-auto bg-zinc-950 px-5 text-zinc-100", "data-open": "{startup_open}", "inert": (!startup_open).then_some(""), "aria-hidden": !startup_open,
                div { class: "w-full max-w-md",
                    div { class: "server-layout-flow", "data-open": "{!offline}", "aria-hidden": offline,
                        div { class: "server-layout-flow-clip text-center text-zinc-300", role: "status", "Открываем CheenHub..." }
                    }
                    div { class: "server-layout-flow", "data-open": "{offline}", "inert": (!offline).then_some(""), "aria-hidden": !offline,
                    div { class: "server-layout-flow-clip",

                    section { class: "w-full max-w-md rounded-lg border border-blue-400/20 bg-zinc-900/90 p-7 shadow-2xl shadow-black/30",
                        p { class: "text-sm font-semibold uppercase text-blue-300", "Нет соединения" }
                        h1 { class: "mt-2 text-2xl font-bold text-white", "CheenHub ждёт интернет" }
                        p { class: "mt-3 text-sm leading-6 text-zinc-300",
                            "Сессия сохранена на этом устройстве. Мы не выходим из аккаунта и продолжим загрузку профиля, когда сервер станет доступен."
                        }
                        button {
                            class: "mt-6 min-h-11 rounded-lg bg-blue-400 px-4 font-bold text-zinc-950 transition hover:bg-blue-300 disabled:cursor-wait disabled:opacity-70",
                            disabled: retrying,
                            onclick: move |_| {
                                load_attempt.with_mut(|attempt| *attempt = attempt.saturating_add(1));
                            },
                            if retrying { "Проверяем..." } else { "Проверить соединение" }
                        }
                        if offline {
                            div { class: "mt-4", crate::features::server_layout::OfflineServerList { expected_user_id, refresh_attempt: load_attempt() } }
                        }
                    }
                    }
                    }
                }
            }
        }
    } else {
        rsx! {}
    };

    rsx! {
        if !startup_open {
        TokenRefresher {
            on_session_expired: move |session_end: SessionEnd| {
                warn!(reason = ?session_end.reason, "showing auth session end reason");
                toast.session_error(session_end.message);
                let _ = navigator.replace(Route::Login {
                    password_reset: None,
                });
            },
        }
        RealtimeProvider {
            crate::features::developer_mode::DeveloperNetworkBridge {}
            AudioPlaybackProvider {
                MicrophoneProvider {
                    CameraProvider {
                        ScreenShareProvider {
                            VoiceConnectionProvider {
                                NotificationsProvider {
                                    ChatImageViewerProvider {
                                        AppShell {}
                                        Outlet::<Route> {}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        }
        {startup}
    }
}
