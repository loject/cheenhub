//! Проверки уровней серверов и парсинга статуса подписки.

use cheenhub_contracts::ServerLimits;

use super::{DEFAULT_SERVER_AUDIO_BITRATE_BPS, ServerLevel, SubscriptionStatus};

#[test]
fn boundary_counts_map_to_expected_levels() {
    assert_eq!(
        ServerLevel::from_active_subscription_count(0),
        ServerLevel::Level0
    );
    assert_eq!(
        ServerLevel::from_active_subscription_count(1),
        ServerLevel::Level1
    );
    assert_eq!(
        ServerLevel::from_active_subscription_count(4),
        ServerLevel::Level1
    );
    assert_eq!(
        ServerLevel::from_active_subscription_count(5),
        ServerLevel::Level2
    );
    assert_eq!(
        ServerLevel::from_active_subscription_count(19),
        ServerLevel::Level2
    );
    assert_eq!(
        ServerLevel::from_active_subscription_count(20),
        ServerLevel::Level3
    );
}

#[test]
fn limits_match_exact_tier_values() {
    assert_eq!(
        ServerLevel::Level0.limits(),
        ServerLimits {
            audio_bitrate_max_bps: 32_000,
            camera_bitrate_max_bps: 700_000,
            screen_share_bitrate_max_bps: 1_500_000,
        }
    );
    assert_eq!(
        ServerLevel::Level1.limits(),
        ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        }
    );
    assert_eq!(
        ServerLevel::Level2.limits(),
        ServerLimits {
            audio_bitrate_max_bps: 64_000,
            camera_bitrate_max_bps: 2_000_000,
            screen_share_bitrate_max_bps: 4_000_000,
        }
    );
    assert_eq!(
        ServerLevel::Level3.limits(),
        ServerLimits {
            audio_bitrate_max_bps: 96_000,
            camera_bitrate_max_bps: 3_000_000,
            screen_share_bitrate_max_bps: 6_000_000,
        }
    );
}

#[test]
fn as_u8_returns_level_number() {
    assert_eq!(ServerLevel::Level0.as_u8(), 0);
    assert_eq!(ServerLevel::Level1.as_u8(), 1);
    assert_eq!(ServerLevel::Level2.as_u8(), 2);
    assert_eq!(ServerLevel::Level3.as_u8(), 3);
}

#[test]
fn default_audio_bitrate_matches_level_zero_limit() {
    assert_eq!(DEFAULT_SERVER_AUDIO_BITRATE_BPS, 32_000);
    assert_eq!(
        DEFAULT_SERVER_AUDIO_BITRATE_BPS,
        ServerLevel::Level0.limits().audio_bitrate_max_bps
    );
}

#[test]
fn subscription_status_parses_known_and_rejects_unknown() {
    assert_eq!(
        SubscriptionStatus::parse("active"),
        Some(SubscriptionStatus::Active)
    );
    assert_eq!(
        SubscriptionStatus::parse("canceled"),
        Some(SubscriptionStatus::Canceled)
    );
    assert_eq!(SubscriptionStatus::parse("bogus"), None);
}

#[test]
fn subscription_status_serializes_to_stable_strings() {
    assert_eq!(SubscriptionStatus::Active.as_str(), "active");
    assert_eq!(SubscriptionStatus::Canceled.as_str(), "canceled");
}
