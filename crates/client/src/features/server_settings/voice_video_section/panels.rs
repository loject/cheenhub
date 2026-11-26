//! Базовые панели секции голоса и видео: заголовки, карточки лимитов и поля выбора.

use dioxus::prelude::*;

use super::VideoProfile;

/// Кодек кодированного видео камеры и демонстрации экрана.
const VIDEO_CODEC: &str = "VP9";

/// Заголовок секции: название и подпись.
pub(super) fn section_heading(title: &'static str, description: &'static str) -> Element {
    rsx! {
        div {
            h4 { class: "text-[16px] font-semibold text-zinc-50", "{title}" }
            p { class: "mt-1 text-[12px] leading-5 text-zinc-500", "{description}" }
        }
    }
}

/// Элемент лимита тарифа: метка и значение.
pub(super) fn limit_item(label: &str, value: &str) -> Element {
    rsx! {
        div { class: "rounded-2xl border border-zinc-800 bg-zinc-900/60 p-4",
            span { class: "block text-[11px] font-medium uppercase tracking-[0.14em] text-zinc-500", "{label}" }
            span { class: "mt-1 block text-[15px] font-semibold text-zinc-100", "{value}" }
        }
    }
}

/// Поле выбора с одним вариантом (только отображение).
pub(super) fn single_option_select(label: &'static str, value: &'static str) -> Element {
    rsx! {
        label { class: "block min-w-0",
            span { class: "mb-2 block text-[13px] font-medium text-zinc-300", "{label}" }
            select {
                class: single_option_control_class(),
                value,
                option { value, "{value}" }
            }
        }
    }
}

/// Отключённый ползунок с меткой значения и пределом полосы.
pub(super) fn locked_range(
    label: &str,
    value_label: impl Into<String>,
    value: u32,
    max: u32,
) -> Element {
    let value_label = value_label.into();
    rsx! {
        div { class: "group/bitrate relative block min-w-0", tabindex: "0",
            div { class: "mb-2 flex items-center justify-between gap-3",
                label { class: "text-[13px] font-medium text-zinc-300", "{label}" }
                span { class: "shrink-0 text-[12px] font-medium text-zinc-200", "{value_label}" }
            }
            input {
                r#type: "range",
                min: "0",
                max: "{max}",
                value: "{value}",
                disabled: true,
                class: "h-10 w-full cursor-default accent-blue-500 disabled:opacity-80",
                "aria-label": "{label}: {value_label}",
            }
        }
    }
}

/// Класс внешнего контейнера поля выбора с одним вариантом.
pub(super) fn single_option_control_class() -> &'static str {
    "h-10 w-full cursor-pointer rounded-xl border border-zinc-800 bg-zinc-950 px-3 text-[13px] text-zinc-100 outline-none transition focus:border-accent/70 focus:ring-4 focus:ring-accent/10"
}

/// Карточка профиля видео: кодек, битрейт с полосой, разрешение и частота кадров.
pub(super) fn video_profile_card(profile: VideoProfile) -> Element {
    rsx! {
        div { class: "rounded-[20px] border border-zinc-800 bg-zinc-950/70 p-5 shadow-[0_18px_60px_rgba(0,0,0,.22)]",
            {section_heading(profile.title, profile.description)}
            div { class: "mt-5 grid gap-4 sm:grid-cols-2",
                {single_option_select("Кодек", VIDEO_CODEC)}
                {locked_range(
                    "Битрейт",
                    profile.bitrate_label,
                    profile.bitrate_kbps,
                    profile.bitrate_max_kbps,
                )}
                {single_option_select("Максимальное разрешение видео", profile.resolution)}
                {single_option_select("Частота кадров", profile.fps)}
            }
        }
    }
}
