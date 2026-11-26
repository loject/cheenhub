//! Секция настроек голоса и видео сервера.

use cheenhub_contracts::ServerTierResponse;
use cheenhub_contracts::media::VOICE_AUDIO_BITRATE_MIN_BPS;
use cheenhub_contracts::rest::ServerVoiceSettings;
use dioxus::prelude::*;
use futures_util::StreamExt;

mod panels;

use self::panels::{
    limit_item, locked_range, section_heading, single_option_select, video_profile_card,
};
use super::api;
use super::realtime::{TierWatchState, subscribe_server_tier_changed, use_server_tier_watch};
use crate::features::realtime::RealtimeHandle;

const AUDIO_CODEC: &str = "Opus";
const AUDIO_BITRATE_MIN_KBPS: u32 = VOICE_AUDIO_BITRATE_MIN_BPS / 1_000;
const AUDIO_BITRATE_STEP_KBPS: u32 = 8;
/// Запас полосы над пределом текущего уровня, чтобы ползунок всегда имел запасный максимум.
const BITRATE_BAR_HEADROOM: u32 = 5;

struct VideoProfile {
    title: &'static str,
    description: &'static str,
    bitrate_label: String,
    bitrate_kbps: u32,
    bitrate_max_kbps: u32,
    resolution: &'static str,
    fps: &'static str,
}

/// Собирает профиль камеры и профиль демонстрации экрана из лимитов уровня сервера.
fn video_profiles(tier: &ServerTierResponse) -> (VideoProfile, VideoProfile) {
    (
        VideoProfile {
            title: "Камера",
            description: "Пределы видео для камеры на этом сервере.",
            bitrate_label: format_mbps(tier.limits.camera_bitrate_max_bps),
            bitrate_kbps: tier.limits.camera_bitrate_max_bps / 1_000,
            bitrate_max_kbps: bar_max_kbps(tier.limits.camera_bitrate_max_bps / 1_000),
            resolution: "1280×720 (HD)",
            fps: "24 fps",
        },
        VideoProfile {
            title: "Демонстрация экрана",
            description: "Пределы видео для показа экрана на этом сервере.",
            bitrate_label: format_mbps(tier.limits.screen_share_bitrate_max_bps),
            bitrate_kbps: tier.limits.screen_share_bitrate_max_bps / 1_000,
            bitrate_max_kbps: bar_max_kbps(tier.limits.screen_share_bitrate_max_bps / 1_000),
            resolution: "До 3840×2160 (4K)",
            fps: "До 60 fps",
        },
    )
}

/// Верхняя граница полосы качества: предел текущего уровня плюс запас.
fn bar_max_kbps(limit_kbps: u32) -> u32 {
    limit_kbps + limit_kbps / BITRATE_BAR_HEADROOM
}

/// Представление лимитов тарифа для отображения в секции настроек.
struct TierLimitsView {
    /// Уровень сервера (0–3).
    level: u8,
    /// Метка лимита аудио в кбит/с.
    audio_label: String,
    /// Метка лимита камеры в Мбит/с.
    camera_label: String,
    /// Метка лимита демонстрации экрана в Мбит/с.
    screen_share_label: String,
}

/// Формирует отображаемые лимиты тарифа из ответа сервера.
fn tier_limits_view(tier: &ServerTierResponse) -> TierLimitsView {
    TierLimitsView {
        level: tier.level,
        audio_label: format!("{} кбит/с", tier.limits.audio_bitrate_max_bps / 1_000),
        camera_label: format_mbps(tier.limits.camera_bitrate_max_bps),
        screen_share_label: format_mbps(tier.limits.screen_share_bitrate_max_bps),
    }
}

/// Форматирует битрейт видео в метку Мбит/с.
fn format_mbps(bps: u32) -> String {
    let mbps = f64::from(bps) / 1_000_000.0;
    if mbps % 1.0 == 0.0 {
        format!("{} Мбит/с", mbps as u32)
    } else {
        format!("{mbps:.1} Мбит/с").replace('.', ",")
    }
}

fn clamp_bitrate_kbps(value: u32, max_kbps: u32) -> u32 {
    value.clamp(AUDIO_BITRATE_MIN_KBPS, max_kbps)
}

/// Рендерит секцию настроек качества голоса и видео сервера.
#[component]
pub(crate) fn ServerVoiceVideoSettingsSection(server_id: String, is_owner: bool) -> Element {
    let mount_server_id = server_id.clone();
    use_hook(move || {
        info!(
            server_id = %mount_server_id,
            settings_section = "voice_video",
            "opened server voice and video settings section"
        );
    });

    let realtime_handle = use_context::<RealtimeHandle>();

    let load_server_id = server_id.clone();
    let mut settings_load = use_resource(move || {
        let request_server_id = load_server_id.clone();
        async move { api::get_voice_settings(request_server_id).await }
    });

    let tier_server_id = server_id.clone();
    let mut tier_load = use_resource(move || {
        let request_server_id = tier_server_id.clone();
        async move { api::get_tier(request_server_id).await }
    });

    let mut tier = use_signal(|| None::<ServerTierResponse>);
    let mut tier_error = use_signal(String::new);

    // Эффект синхронизирует отображение с первой загрузкой. Свежее событие realtime
    // (use_future ниже) никогда не перезаписывается данными из медленной первой загрузки:
    // пока события уже обновили отображение, эффекту не остаётся делать ничего.
    let effect_server_id = server_id.clone();
    use_effect(move || {
        let Some(result) = tier_load.read().clone() else {
            return;
        };
        if tier().is_some() {
            return;
        }
        match result {
            Ok(response) => {
                info!(
                    server_id = %effect_server_id,
                    level = response.level,
                    "loaded server tier in settings ui"
                );
                tier.set(Some(response));
                tier_error.set(String::new());
            }
            Err(error) => {
                warn!(
                    %error,
                    server_id = %effect_server_id,
                    "failed to load server tier in settings ui"
                );
                tier_error.set(error);
            }
        }
    });

    let mut saved_bitrate_bps = use_signal(|| None::<u32>);
    let mut load_error = use_signal(String::new);
    let mut snapshot_generation = use_signal(|| 0u64);
    let subscription_server_id = server_id.clone();
    let subscription_realtime = realtime_handle.clone();
    use_future(move || {
        let realtime = subscription_realtime.clone();
        let server_id = subscription_server_id.clone();
        async move {
            let mut events = subscribe_server_tier_changed(&realtime, server_id);
            while let Some(event) = events.next().await {
                info!(
                    server_id = %event.server_id,
                    level = event.level,
                    "updated server tier in settings ui"
                );
                tier.set(Some(ServerTierResponse {
                    level: event.level,
                    active_subscription_count: event.active_subscription_count,
                    limits: event.limits,
                }));
                tier_error.set(String::new());
                if let Some(bitrate) = event.stored_audio_bitrate_bps {
                    let generation = *snapshot_generation.peek();
                    snapshot_generation.set(generation.wrapping_add(1));
                    saved_bitrate_bps.set(Some(bitrate));
                    load_error.set(String::new());
                }
            }
        }
    });

    let (watch_state, mut watch_task) =
        use_server_tier_watch(realtime_handle.clone(), server_id.clone());
    let tier_current = watch_state() == TierWatchState::Current;

    let draft_kbps = use_signal(|| None::<u32>);
    let save_error = use_signal(String::new);
    let is_saving = use_signal(|| false);

    let effect_server_id = server_id.clone();
    use_effect(move || {
        if saved_bitrate_bps().is_some() {
            return;
        }
        let Some(result) = settings_load.read().clone() else {
            return;
        };
        match result {
            Ok(settings) => {
                info!(
                    server_id = %effect_server_id,
                    audio_bitrate_bps = settings.audio_bitrate_bps,
                    "loaded server voice settings in settings ui"
                );
                saved_bitrate_bps.set(Some(settings.audio_bitrate_bps));
                load_error.set(String::new());
            }
            Err(error) => {
                warn!(%error, server_id = %effect_server_id, "failed to load server voice settings in settings ui");
                load_error.set(error);
            }
        }
    });

    // Состояние resource — единственный признак загрузки: после retry "restart()"
    // значение не сбрасывается, но state возвращается в Pending.
    let tier_loading = tier().is_none() && matches!(tier_load.state()(), UseResourceState::Pending);
    let settings_loading = saved_bitrate_bps().is_none()
        && matches!(settings_load.state()(), UseResourceState::Pending);
    let tier_max_kbps = tier()
        .as_ref()
        .map(|value| value.limits.audio_bitrate_max_bps / 1_000)
        .unwrap_or(AUDIO_BITRATE_MIN_KBPS);
    let tier_view = tier().as_ref().map(tier_limits_view);
    let video_cards = tier().as_ref().map(video_profiles);
    let is_loading = settings_loading || tier_loading;
    let loaded_kbps =
        saved_bitrate_bps().map(|bitrate| clamp_bitrate_kbps(bitrate / 1_000, tier_max_kbps));

    rsx! {
        div { class: "space-y-4 pb-24 xl:pb-0",
            div { class: "rounded-[20px] border border-zinc-800 bg-zinc-950/70 p-5 shadow-[0_18px_60px_rgba(0,0,0,.22)]",
                div { class: "flex flex-col gap-4 lg:flex-row lg:items-start lg:justify-between",
                    div { class: "min-w-0",
                        h3 { class: "text-[18px] font-semibold text-zinc-50", "Голос и видео" }
                        p { class: "mt-2 max-w-2xl text-[13px] leading-6 text-zinc-500",
                            "Параметры качества, которые применяются к голосовым комнатам сервера."
                        }
                    }
                }
            }

            div { class: "rounded-[20px] border border-zinc-800 bg-zinc-950/70 p-5 shadow-[0_18px_60px_rgba(0,0,0,.22)]",
                {section_heading(
                    "Тариф сервера",
                    "Уровень доступа и ограничения качества для голосовых комнат.",
                )}
                if !tier_current {
                    div { class: "mt-4 rounded-xl border border-amber-500/20 bg-amber-500/10 p-3 text-[12px] text-amber-200",
                        if watch_state() == TierWatchState::Syncing {
                            span { "Обновляем тариф сервера. Настройки временно недоступны." }
                        } else {
                            span { "Не удалось обновить тариф. Показанные ограничения могут быть устаревшими." }
                            button { class: "ml-3 underline", r#type: "button", onclick: move |_| watch_task.restart(), "Повторить" }
                        }
                    }
                }
                if tier_loading {
                    div { class: "mt-5 space-y-3",
                        div { class: "h-8 animate-pulse rounded-xl border border-zinc-800 bg-zinc-900/55" }
                        div { class: "h-8 animate-pulse rounded-xl border border-zinc-800 bg-zinc-900/40" }
                    }
                } else if !tier_error().is_empty() {
                    div { class: "mt-5 rounded-2xl border border-red-500/20 bg-red-500/10 p-4",
                        p { class: "text-[13px] font-medium text-red-100", "Не удалось загрузить тариф сервера" }
                        p { class: "mt-1 text-[12px] leading-5 text-red-200", "{tier_error()}" }
                        button {
                            r#type: "button",
                            class: "mt-3 rounded-xl border border-zinc-700 bg-zinc-900/80 px-4 py-2 text-[12px] font-medium text-zinc-200 transition hover:border-zinc-600 hover:bg-zinc-900",
                            onclick: move |_| {
                                tier_error.set(String::new());
                                tier_load.restart();
                            },
                            "Повторить"
                        }
                    }
                } else if let Some(view) = tier_view {
                    div { class: "mt-5",
                        span { class: "inline-flex rounded-full border border-accent/25 bg-accent/10 px-3 py-1 text-[12px] font-medium text-blue-200",
                            "Уровень {view.level}"
                        }
                        div { class: "mt-4 grid gap-3 sm:grid-cols-3",
                            {limit_item("Аудио", &view.audio_label)}
                            {limit_item("Камера", &view.camera_label)}
                            {limit_item("Демонстрация экрана", &view.screen_share_label)}
                        }
                    }
                }
            }

            div { class: "rounded-[20px] border border-zinc-800 bg-zinc-950/70 p-5 shadow-[0_18px_60px_rgba(0,0,0,.22)]",
                {section_heading(
                    "Аудио",
                    "Параметры голоса и целевой битрейт микрофона.",
                )}
                if is_loading {
                    div { class: "mt-5 space-y-3",
                        div { class: "h-10 animate-pulse rounded-xl border border-zinc-800 bg-zinc-900/55" }
                        div { class: "h-10 animate-pulse rounded-xl border border-zinc-800 bg-zinc-900/40" }
                    }
                } else if !load_error().is_empty() && saved_bitrate_bps().is_none() {
                    div { class: "mt-5 rounded-2xl border border-red-500/20 bg-red-500/10 p-4",
                        p { class: "text-[13px] font-medium text-red-100", "Не удалось загрузить настройки голоса" }
                        p { class: "mt-1 text-[12px] leading-5 text-red-200", "{load_error()}" }
                        button {
                            r#type: "button",
                            class: "mt-3 rounded-xl border border-zinc-700 bg-zinc-900/80 px-4 py-2 text-[12px] font-medium text-zinc-200 transition hover:border-zinc-600 hover:bg-zinc-900",
                            onclick: move |_| {
                                load_error.set(String::new());
                                settings_load.restart();
                            },
                            "Повторить"
                        }
                    }
                } else if tier_error().is_empty() {
                    div { class: "mt-5 grid gap-4 lg:grid-cols-2",
                        {single_option_select("Кодек", AUDIO_CODEC)}
                        if is_owner && tier_current && loaded_kbps.is_some() {
                            {editable_bitrate_range(
                                server_id.clone(),
                                tier_max_kbps,
                                saved_bitrate_bps,
                                snapshot_generation,
                                draft_kbps,
                                save_error,
                                is_saving,
                            )}
                        } else if let Some(kbps) = loaded_kbps {
                            {locked_range(
                                "Битрейт",
                                format!("{kbps} кбит/с"),
                                kbps,
                                tier_max_kbps,
                            )}
                        }
                    }
                } else {
                    p { class: "mt-5 text-[12px] leading-5 text-zinc-500",
                        "Уровень тарифа недоступен — лимит аудио нельзя отобразить."
                    }
                }
            }

            div { class: "grid gap-4 xl:grid-cols-2",
                if tier_loading {
                    div { class: "col-span-full space-y-3",
                        div { class: "h-24 animate-pulse rounded-[20px] border border-zinc-800 bg-zinc-900/55" }
                        div { class: "h-24 animate-pulse rounded-[20px] border border-zinc-800 bg-zinc-900/40" }
                    }
                } else if !tier_error().is_empty() {
                    div { class: "col-span-full",
                        div { class: "rounded-[20px] border border-zinc-800 bg-zinc-950/70 p-5",
                            p { class: "text-[13px] font-medium text-zinc-200", "Видеоограничения недоступны" }
                            p { class: "mt-1 text-[12px] leading-5 text-zinc-500", "Проверьте уровень тарифа сервера и попробуйте ещё раз." }
                        }
                    }
                } else if let Some((camera_profile, screen_share_profile)) = video_cards {
                    {video_profile_card(camera_profile)}
                    {video_profile_card(screen_share_profile)}
                }
            }
        }
    }
}

fn editable_bitrate_range(
    server_id: String,
    max_kbps: u32,
    mut saved_bitrate_bps: Signal<Option<u32>>,
    snapshot_generation: Signal<u64>,
    mut draft_kbps: Signal<Option<u32>>,
    mut save_error_signal: Signal<String>,
    mut is_saving: Signal<bool>,
) -> Element {
    let saved_bps = saved_bitrate_bps().unwrap_or(VOICE_AUDIO_BITRATE_MIN_BPS);
    let saved_kbps = saved_bps / 1_000;
    let effective_kbps = clamp_bitrate_kbps(saved_kbps, max_kbps);
    let edited_kbps =
        draft_kbps().filter(|value| (AUDIO_BITRATE_MIN_KBPS..=max_kbps).contains(value));
    let draft_value = edited_kbps.unwrap_or(effective_kbps);
    let save_kbps = edited_kbps.filter(|value| value * 1_000 != saved_bps);
    let saving = is_saving();
    let save_error = save_error_signal();

    rsx! {
        div { class: "group/bitrate relative block min-w-0", tabindex: "0",
            div { class: "mb-2 flex items-center justify-between gap-3",
                label { class: "text-[13px] font-medium text-zinc-300", "Битрейт" }
                span { class: "shrink-0 text-[12px] font-medium text-zinc-200", "{draft_value} кбит/с" }
            }
            input {
                r#type: "range",
                min: "{AUDIO_BITRATE_MIN_KBPS}",
                max: "{max_kbps}",
                step: "{AUDIO_BITRATE_STEP_KBPS}",
                value: "{draft_value}",
                disabled: saving,
                oninput: move |event| {
                    let parsed: u32 = event.value().parse().unwrap_or(AUDIO_BITRATE_MIN_KBPS);
                    draft_kbps.set(Some(clamp_bitrate_kbps(parsed, max_kbps)));
                },
                class: "h-10 w-full cursor-pointer accent-blue-500",
                "aria-label": "Битрейт аудио, кбит/с",
            }
            if saved_kbps > max_kbps {
                p { class: "mt-1 text-[12px] leading-5 text-zinc-400",
                    "Сохранено {saved_kbps} кбит/с. Сейчас действует {effective_kbps} кбит/с."
                }
            }
            div { class: "mt-3 flex min-h-8 items-center gap-3",
                button {
                    r#type: "button",
                    disabled: saving || save_kbps.is_none(),
                    class: if saving || save_kbps.is_none() {
                        "rounded-xl border border-zinc-800 bg-zinc-900/60 px-4 py-2 text-[12px] font-medium text-zinc-500 cursor-not-allowed"
                    } else {
                        "rounded-xl border border-accent/40 bg-accent px-4 py-2 text-[12px] font-medium text-white transition hover:bg-blue-400"
                    },
                    onclick: move |event| {
                        event.prevent_default();
                        if is_saving() {
                            return;
                        }
                        let Some(save_kbps) = save_kbps else {
                            return;
                        };
                        let save_server_id = server_id.clone();
                        let generation_at_save = *snapshot_generation.peek();
                        is_saving.set(true);
                        save_error_signal.set(String::new());
                        spawn(async move {
                            let result = api::update_voice_settings(
                                save_server_id.clone(),
                                ServerVoiceSettings {
                                    audio_bitrate_bps: save_kbps * 1_000,
                                },
                            )
                            .await;
                            is_saving.set(false);
                            match result {
                                Ok(settings) => {
                                    info!(
                                        server_id = %save_server_id,
                                        audio_bitrate_bps = settings.audio_bitrate_bps,
                                        "saved server voice settings in settings ui"
                                    );
                                    if *snapshot_generation.peek() == generation_at_save {
                                        saved_bitrate_bps.set(Some(settings.audio_bitrate_bps));
                                    }
                                    draft_kbps.set(None);
                                    save_error_signal.set(String::new());
                                }
                                Err(error) => {
                                    warn!(%error, server_id = %save_server_id, "failed to save server voice settings in settings ui");
                                    save_error_signal.set(error);
                                }
                            }
                        });
                    },
                    if saving { "Сохраняем..." } else { "Сохранить" }
                }
                if !save_error.is_empty() {
                    span { class: "text-[12px] leading-5 text-red-300", "{save_error}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
