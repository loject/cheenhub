use cheenhub_contracts::rest::{CreateServerInviteRequest, RegisterRequest, ServerVoiceSettings};

use super::*;

async fn registered_user(
    state: &AppState,
    nickname: &str,
    email: &str,
) -> cheenhub_contracts::rest::AuthResponse {
    auth_application::register(
        state,
        RegisterRequest {
            nickname: nickname.to_owned(),
            email: email.to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("registration should succeed")
}

#[tokio::test]
async fn owner_can_update_server_voice_settings() {
    let state = state();
    let auth = registered_user(
        &state,
        "voice_settings_owner",
        "voice-settings-owner@example.com",
    )
    .await;
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Voice Settings Hub".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");

    let updated = update_voice_settings(
        &state,
        &auth.access_token,
        server.server.id.clone(),
        ServerVoiceSettings {
            audio_bitrate_bps: 30_000,
        },
    )
    .await
    .expect("voice settings update should succeed");

    assert_eq!(updated.audio_bitrate_bps, 30_000);

    let loaded = get_voice_settings(&state, &auth.access_token, server.server.id)
        .await
        .expect("voice settings should load");
    assert_eq!(loaded.audio_bitrate_bps, 30_000);
}

#[tokio::test]
async fn update_rejects_bitrate_above_tier_max() {
    let state = state();
    let auth = registered_user(
        &state,
        "voice_settings_tier_max_owner",
        "voice-settings-tier-max@example.com",
    )
    .await;
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Voice Settings Tier Max".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");

    let error = update_voice_settings(
        &state,
        &auth.access_token,
        server.server.id,
        ServerVoiceSettings {
            audio_bitrate_bps: 32_001,
        },
    )
    .await
    .expect_err("bitrate above tier max should fail");

    assert!(
        matches!(error, ServerError::BadRequest(ref message) if message.contains("от 16 до 32 кбит/с"))
    );
}

#[tokio::test]
async fn update_accepts_bitrate_within_tier() {
    let state = state();
    let auth = registered_user(
        &state,
        "voice_settings_within_tier_owner",
        "voice-settings-within-tier@example.com",
    )
    .await;
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Voice Settings Within Tier".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");

    let updated = update_voice_settings(
        &state,
        &auth.access_token,
        server.server.id.clone(),
        ServerVoiceSettings {
            audio_bitrate_bps: 30_000,
        },
    )
    .await
    .expect("voice settings update within tier should succeed");

    assert_eq!(updated.audio_bitrate_bps, 30_000);

    let loaded = get_voice_settings(&state, &auth.access_token, server.server.id)
        .await
        .expect("voice settings should load");
    assert_eq!(loaded.audio_bitrate_bps, 30_000);
}

#[tokio::test]
async fn non_owner_cannot_update_server_voice_settings() {
    let state = state();
    let owner_auth = registered_user(
        &state,
        "voice_settings_real_owner",
        "voice-settings-real-owner@example.com",
    )
    .await;
    let guest_auth = registered_user(
        &state,
        "voice_settings_guest",
        "voice-settings-guest@example.com",
    )
    .await;
    let server = create(
        &state,
        &owner_auth.access_token,
        CreateServerRequest {
            name: "Voice Settings Private".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");

    let error = update_voice_settings(
        &state,
        &guest_auth.access_token,
        server.server.id,
        ServerVoiceSettings {
            audio_bitrate_bps: 30_000,
        },
    )
    .await
    .expect_err("non-owner update should fail");

    assert!(matches!(error, ServerError::NotFound(_)));
}

#[tokio::test]
async fn voice_settings_rejects_out_of_range_bitrate() {
    let state = state();
    let auth = registered_user(
        &state,
        "voice_settings_range_owner",
        "voice-settings-range@example.com",
    )
    .await;
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Voice Settings Range".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");

    for bitrate in [8_000_u32, 128_000_u32] {
        let error = update_voice_settings(
            &state,
            &auth.access_token,
            server.server.id.clone(),
            ServerVoiceSettings {
                audio_bitrate_bps: bitrate,
            },
        )
        .await
        .expect_err("out-of-range bitrate should fail");

        assert!(matches!(error, ServerError::BadRequest(_)));
    }
}

#[tokio::test]
async fn member_can_read_server_voice_settings() {
    let state = state();
    let owner_auth = registered_user(
        &state,
        "voice_settings_member_owner",
        "voice-settings-member-owner@example.com",
    )
    .await;
    let member_auth = registered_user(
        &state,
        "voice_settings_member",
        "voice-settings-member@example.com",
    )
    .await;
    let server = create(
        &state,
        &owner_auth.access_token,
        CreateServerRequest {
            name: "Voice Settings Members".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");
    let invite = create_invite(
        &state,
        &owner_auth.access_token,
        server.server.id.clone(),
        CreateServerInviteRequest {
            max_uses: None,
            expires_in_days: None,
        },
    )
    .await
    .expect("invite creation should succeed");
    accept_invite(&state, &member_auth.access_token, invite.code)
        .await
        .expect("member should join");

    let loaded = get_voice_settings(&state, &member_auth.access_token, server.server.id)
        .await
        .expect("member voice settings should load");
    assert_eq!(
        loaded.audio_bitrate_bps,
        crate::features::server_subscriptions::domain::DEFAULT_SERVER_AUDIO_BITRATE_BPS
    );
}

#[tokio::test]
async fn queued_voice_settings_update_rejects_revoked_session() {
    let state = state();
    let auth = registered_user(
        &state,
        "queued_voice_owner",
        "queued-voice-owner@example.com",
    )
    .await;
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Queued Voice Settings".to_owned(),
        },
    )
    .await
    .unwrap();
    let server_id = uuid::Uuid::parse_str(&server.server.id).unwrap();
    let user_id = uuid::Uuid::parse_str(&auth.user.id).unwrap();
    let before = get_voice_settings(&state, &auth.access_token, server.server.id.clone())
        .await
        .unwrap();
    let quality = state.server_quality_changes.lock(server_id).await;
    let mut update = std::pin::pin!(update_voice_settings(
        &state,
        &auth.access_token,
        server.server.id,
        ServerVoiceSettings {
            audio_bitrate_bps: 24_000
        }
    ));
    assert!(futures_util::poll!(update.as_mut()).is_pending());
    state
        .auth_store
        .revoke_user_sessions(&user_id, chrono::Utc::now())
        .await
        .unwrap();
    drop(quality);

    let error = tokio::time::timeout(std::time::Duration::from_secs(2), update)
        .await
        .unwrap()
        .unwrap_err();
    assert!(matches!(error, ServerError::Unauthorized(_)));
    assert_eq!(
        state
            .server_store
            .find_server(&server_id)
            .await
            .unwrap()
            .unwrap()
            .audio_bitrate_bps,
        before.audio_bitrate_bps
    );
}

#[tokio::test]
async fn voice_settings_update_publishes_stored_bitrate_to_watching_streams() {
    use crate::realtime::{EnvelopeSink, WebSocketOutbound};
    use cheenhub_contracts::realtime::{
        RealtimeEnvelope, RealtimeKind, RealtimeModule, ServerKind, ServerTierChanged,
    };
    let state = state();
    let owner = registered_user(&state, "voice_watch_owner", "voice-watch-owner@example.com").await;
    let server = create(
        &state,
        &owner.access_token,
        CreateServerRequest {
            name: "Watch Hub".to_owned(),
        },
    )
    .await
    .unwrap()
    .server;
    let server_id = Uuid::parse_str(&server.id).unwrap();
    let user_id = Uuid::parse_str(&owner.user.id).unwrap();
    let stream_id = Uuid::new_v4();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    state
        .realtime_hub
        .register_stream(
            stream_id,
            RealtimeModule::Server,
            user_id,
            EnvelopeSink::websocket(sender),
        )
        .await;
    assert!(
        state
            .realtime_hub
            .set_server_watch(stream_id, server_id, Uuid::new_v4(), true)
    );

    update_voice_settings(
        &state,
        &owner.access_token,
        server.id.clone(),
        ServerVoiceSettings {
            audio_bitrate_bps: 24_000,
        },
    )
    .await
    .unwrap();
    let outbound = tokio::time::timeout(std::time::Duration::from_secs(2), receiver.recv())
        .await
        .unwrap()
        .unwrap();
    let envelope: RealtimeEnvelope = match outbound {
        WebSocketOutbound::PreparedEnvelope(text) => serde_json::from_str(text.as_str()).unwrap(),
        WebSocketOutbound::Envelope(envelope) => envelope,
        _ => panic!("ожидалось событие качества"),
    };
    assert_eq!(
        envelope.kind,
        RealtimeKind::Server(ServerKind::ServerTierChanged)
    );
    let event: ServerTierChanged = serde_json::from_value(envelope.payload).unwrap();
    assert_eq!(event.server_id, server.id);
    assert_eq!(event.stored_audio_bitrate_bps, Some(24_000));
    assert_eq!(
        event.quality_revision,
        Some(state.server_quality_changes.revision())
    );
}
