//! Проверки отображения лимитов тарифа в секции голоса и видео.

use cheenhub_contracts::{ServerLimits, ServerTierResponse};
use dioxus::core::{AttributeValue, Mutation};
use dioxus::prelude::*;

use super::{editable_bitrate_range, tier_limits_view, video_profiles};

fn tier() -> ServerTierResponse {
    ServerTierResponse {
        level: 2,
        active_subscription_count: 4,
        limits: ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        },
    }
}

#[test]
fn settings_page_renders_tier_limits() {
    let tier = tier();

    let view = tier_limits_view(&tier);

    assert_eq!(view.level, 2);
    assert_eq!(view.audio_label, "48 кбит/с");
    assert_eq!(view.camera_label, "1,2 Мбит/с");
    assert_eq!(view.screen_share_label, "2,5 Мбит/с");
}

#[test]
fn settings_page_renders_formatted_limits_without_fraction_for_whole_mbps() {
    let tier = ServerTierResponse {
        limits: ServerLimits {
            audio_bitrate_max_bps: 16_000,
            camera_bitrate_max_bps: 2_000_000,
            screen_share_bitrate_max_bps: 6_000_000,
        },
        ..tier()
    };

    let view = tier_limits_view(&tier);

    assert_eq!(view.camera_label, "2 Мбит/с");
    assert_eq!(view.screen_share_label, "6 Мбит/с");
    assert_eq!(view.audio_label, "16 кбит/с");
}

#[test]
fn lower_tier_does_not_enable_saving_an_untouched_bitrate() {
    fn view() -> Element {
        editable_bitrate_range(
            "server".to_owned(),
            32,
            use_signal(|| Some(64_000)),
            use_signal(|| 0u64),
            use_signal(|| Some(64)),
            use_signal(String::new),
            use_signal(|| false),
        )
    }

    let mut dom = VirtualDom::new(view);
    let edits = dom.rebuild_to_vec().edits;
    let disabled = edits.iter().any(|edit| matches!(edit,
        Mutation::SetAttribute { name, value: AttributeValue::Bool(true), .. } if name == "disabled"
    ));

    assert!(
        disabled,
        "снижение уровня не должно активировать сохранение"
    );
}

#[test]
fn screen_share_profile_describes_the_highest_picker_quality() {
    let (_, screen) = video_profiles(&tier());

    assert!(screen.resolution.contains("3840×2160"));
    assert!(screen.fps.contains("60 fps"));
}
