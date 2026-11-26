use super::*;

use crate::realtime::{ServerKind, ServerTierChanged, VoiceRoomSnapshot};

#[test]
fn limits_roundtrip() {
    let limits = ServerLimits {
        audio_bitrate_max_bps: 32_000,
        camera_bitrate_max_bps: 1_000_000,
        screen_share_bitrate_max_bps: 2_500_000,
    };

    let decoded: ServerLimits =
        serde_json::from_str(&serde_json::to_string(&limits).expect("limits serializes"))
            .expect("limits decodes");

    assert_eq!(decoded, limits);
}

#[test]
fn tier_response_roundtrip() {
    let response = ServerTierResponse {
        level: 2,
        active_subscription_count: 17,
        limits: ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 3_000_000,
        },
    };

    let decoded: ServerTierResponse =
        serde_json::from_str(&serde_json::to_string(&response).expect("response serializes"))
            .expect("response decodes");

    assert_eq!(decoded, response);
}

#[test]
fn tier_changed_roundtrip() {
    let change = ServerTierChanged {
        server_id: "server-id".to_owned(),
        stored_audio_bitrate_bps: Some(32_000),
        quality_revision: Some(1),
        level: 3,
        active_subscription_count: 4,
        limits: ServerLimits {
            audio_bitrate_max_bps: 64_000,
            camera_bitrate_max_bps: 1_500_000,
            screen_share_bitrate_max_bps: 4_000_000,
        },
    };

    let decoded: ServerTierChanged =
        serde_json::from_str(&serde_json::to_string(&change).expect("event serializes"))
            .expect("event decodes");

    assert_eq!(decoded, change);

    let mut legacy = serde_json::to_value(&change).unwrap();
    let fields = legacy.as_object_mut().unwrap();
    fields.remove("stored_audio_bitrate_bps");
    fields.remove("quality_revision");
    let decoded: ServerTierChanged = serde_json::from_value(legacy).unwrap();
    assert_eq!(decoded.stored_audio_bitrate_bps, None);
    assert_eq!(decoded.quality_revision, None);
}

#[test]
fn voice_room_snapshot_with_and_without_limits() {
    let limits = ServerLimits {
        audio_bitrate_max_bps: 32_000,
        camera_bitrate_max_bps: 1_000_000,
        screen_share_bitrate_max_bps: 2_500_000,
    };
    let with_limits = VoiceRoomSnapshot {
        server_id: "server-id".to_owned(),
        room_id: "room-id".to_owned(),
        participants: Vec::new(),
        self_session_id: None,
        audio_bitrate_bps: Some(32_000),
        quality_revision: None,
        limits: Some(limits),
    };

    let json = serde_json::to_string(&with_limits).expect("snapshot serializes");
    let decoded: VoiceRoomSnapshot =
        serde_json::from_str(&json).expect("limits-carrying snapshot decodes");

    assert!(json.contains("limits"));
    assert_eq!(decoded, with_limits);
    assert_eq!(decoded.limits, Some(limits));

    // Старый сервер или DM не выставляют limits: поле отсутствует в JSON,
    // но декодинг снимка не должен падать от его отсутствия.
    let without_limits = VoiceRoomSnapshot {
        limits: None,
        ..with_limits.clone()
    };

    let json = serde_json::to_value(&without_limits).expect("snapshot serializes");
    assert!(json.get("limits").is_none());

    let decoded: VoiceRoomSnapshot =
        serde_json::from_value(json).expect("snapshot without limits decodes");

    assert_eq!(decoded, without_limits);
    assert_eq!(decoded.limits, None);
}

#[test]
fn server_tier_changed_kind_name() {
    assert_eq!(
        serde_json::to_value(ServerKind::ServerTierChanged).unwrap(),
        "server_tier_changed"
    );
}
