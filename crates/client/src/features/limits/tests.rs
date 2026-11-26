//! Проверки DM-fallback и серверных лимитов для демонстрации экрана.

use super::*;

#[test]
fn effective_screen_share_limit_falls_back_to_default_without_limits() {
    assert!((effective_screen_share_limit_mbps(None) - 1.5).abs() < 1e-9);
}

#[test]
fn effective_screen_share_limit_uses_server_override() {
    let limits = ServerLimits {
        audio_bitrate_max_bps: 48_000,
        camera_bitrate_max_bps: 1_200_000,
        screen_share_bitrate_max_bps: 4_000_000,
    };

    assert!((effective_screen_share_limit_mbps(Some(limits)) - 4.0).abs() < 1e-9);
}
