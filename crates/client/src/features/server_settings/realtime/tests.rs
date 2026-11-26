//! Проверки декодирования realtime-событий уровня подписки сервера.

use cheenhub_contracts::ServerLimits;
use cheenhub_contracts::realtime::{
    RealtimeEnvelope, RealtimeKind, RealtimeModule, ServerKind, ServerTierChanged,
};

use super::decode_server_tier_changed;

fn tier_event(server_id: &str) -> ServerTierChanged {
    ServerTierChanged {
        server_id: server_id.to_owned(),
        stored_audio_bitrate_bps: Some(32_000),
        quality_revision: Some(1),
        level: 2,
        active_subscription_count: 3,
        limits: ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        },
    }
}

#[test]
fn server_tier_changed_decode() {
    let event = tier_event("server-1");
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Server,
        RealtimeKind::Server(ServerKind::ServerTierChanged),
        None,
        event.clone(),
    )
    .unwrap();

    assert_eq!(
        decode_server_tier_changed(envelope, "server-1"),
        Some(event)
    );
}

#[test]
fn server_tier_changed_decode_drops_foreign_server() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Server,
        RealtimeKind::Server(ServerKind::ServerTierChanged),
        None,
        tier_event("another-server"),
    )
    .unwrap();

    assert_eq!(decode_server_tier_changed(envelope, "server-1"), None);
}

#[test]
fn server_tier_changed_decode_drops_unrelated_kind() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Server,
        RealtimeKind::Server(ServerKind::ListServerRoles),
        None,
        ServerTierChanged {
            server_id: "server-1".to_owned(),
            stored_audio_bitrate_bps: Some(32_000),
            quality_revision: Some(1),
            level: 2,
            active_subscription_count: 3,
            limits: ServerLimits {
                audio_bitrate_max_bps: 48_000,
                camera_bitrate_max_bps: 1_200_000,
                screen_share_bitrate_max_bps: 2_500_000,
            },
        },
    )
    .unwrap();

    assert_eq!(decode_server_tier_changed(envelope, "server-1"), None);
}

#[test]
fn server_tier_changed_decode_drops_wrong_module_envelope() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::VoiceChat,
        RealtimeKind::VoiceChat(
            cheenhub_contracts::realtime::VoiceChatKind::ServerAudioBitrateUpdated,
        ),
        None,
        cheenhub_contracts::realtime::ServerAudioBitrate {
            server_id: "server-1".to_owned(),
            audio_bitrate_bps: 48_000,
            quality_revision: None,
            limits: None,
        },
    )
    .unwrap();

    assert_eq!(decode_server_tier_changed(envelope, "server-1"), None);
}

#[test]
fn server_tier_changed_decode_drops_malformed_payload() {
    // Конверт с валидными module/kind, но с неподходящей payload: декодер
    // обязан пропускать такое событие, а не паниковать или маскировать его.
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Server,
        RealtimeKind::Server(ServerKind::ServerTierChanged),
        None,
        "не-тариф".to_owned(),
    )
    .unwrap();

    assert_eq!(decode_server_tier_changed(envelope, "server-1"), None);
}
