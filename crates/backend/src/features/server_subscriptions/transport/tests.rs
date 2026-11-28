//! Проверки GET /servers/{id}/tier, POST /servers/{id}/subscriptions и DELETE /servers/{id}/subscriptions/me.

use std::sync::Arc;

use axum::{
    body::Body,
    extract::{Json, Path, State},
    http::{HeaderMap, Request, StatusCode},
    response::{IntoResponse, Response},
};
use cheenhub_contracts::ServerLimits;
use cheenhub_contracts::ServerTierResponse;
use cheenhub_contracts::realtime::{
    RealtimeEnvelope, RealtimeKind, RealtimeModule, ServerAudioBitrate, ServerKind,
    ServerTierChanged, VoiceChatKind,
};
use cheenhub_contracts::rest::{ApiError, CreateServerSubscriptionRequest, RegisterRequest};
use tower::ServiceExt;
use uuid::Uuid;

use super::handlers::{cancel_own_subscription, create_own_subscription, get_tier};
use crate::features::auth::email::tests::TestAuthMailer;
use crate::features::auth::infrastructure::InMemoryAuthStore;
use crate::features::auth::security::keys::AuthKeys;
use crate::features::images::infrastructure::InMemoryImageStore;
use crate::features::server_subscriptions::error::SubscriptionError;
use crate::features::server_subscriptions::infrastructure::InMemoryServerSubscriptionStore;
use crate::features::servers::domain::Server;
use crate::features::servers::infrastructure::InMemoryServerStore;
use crate::features::social::infrastructure::InMemorySocialStore;
use crate::features::text_chat::infrastructure::{
    InMemoryChatAttachmentObjectStore, InMemoryTextChatStore,
};
use crate::features::voice_chat::infrastructure::InMemoryVoicePresenceStore;
use crate::realtime::hub::RealtimeHub;
use crate::realtime::{EnvelopeSink, WebSocketOutbound};
use crate::state::AppState;

mod mutation_order;
mod temporary_api_flag;
mod tier_watch;

fn state() -> AppState {
    AppState {
        auth_store: Arc::new(InMemoryAuthStore::default()),
        auth_mailer: Arc::new(TestAuthMailer::default()),
        host_settings_store: Arc::new(
            crate::features::host_settings::infrastructure::InMemoryHostSettingsStore::default(),
        ),
        host_metrics: Arc::new(
            crate::features::host_settings::metrics_monitor::HostMetricsMonitor::disabled(),
        ),
        host_logs: Arc::new(crate::telemetry::HostLogHub::default()),
        server_store: Arc::new(InMemoryServerStore::default()),
        layout_store: Arc::new(Default::default()),
        layout_admission: Arc::new(Default::default()),
        subscription_store: Arc::new(InMemoryServerSubscriptionStore::default()),
        server_quality_changes: Arc::new(Default::default()),
        social_store: Arc::new(InMemorySocialStore::default()),
        text_chat_store: Arc::new(InMemoryTextChatStore::default()),
        chat_attachment_object_store: Arc::new(InMemoryChatAttachmentObjectStore::new(
            "test-chat-images",
        )),
        image_store: Arc::new(InMemoryImageStore::default()),
        push_notifications: Arc::new(
            crate::features::push_notifications::application::PushNotifications::disabled(
                Arc::new(InMemoryAuthStore::default()),
            ),
        ),
        image_processing_queue: Arc::new(tokio::sync::Semaphore::new(1)),
        contact_pair_guards: Arc::new(Default::default()),
        voice_presence_store: Arc::new(InMemoryVoicePresenceStore::default()),
        voice_room_invite_store: Arc::new(
            crate::features::voice_chat::infrastructure::InMemoryVoiceRoomInviteStore::default(),
        ),
        direct_call_store: Arc::new(
            crate::features::voice_chat::infrastructure::InMemoryDirectCallStore::default(),
        ),
        typing_store: Arc::new(crate::features::typing::InMemoryTypingStore::default()),
        realtime_hub: Arc::new(RealtimeHub::default()),
        auth_keys: AuthKeys::generate_for_tests(),
        access_token_lifetime_minutes: 15,
        refresh_token_lifetime_days: 30,
        google_oauth_client_id: Some("test-google-client".to_owned()),
        google_oauth_client_secret: Some("test-google-secret".to_owned()),
        google_oauth_redirect_uri: Some(
            "http://localhost/api/auth/oauth/google/callback".to_owned(),
        ),
        cheenhub_client_base_url: "http://localhost".to_owned(),
        cheenhub_api_base_url: "http://localhost/api".to_owned(),
        oauth_state_lifetime_minutes: 10,
        oauth_handoff_lifetime_minutes: 5,
        oauth_registration_lifetime_minutes: 15,
        password_reset_token_lifetime_minutes: 30,
    }
}

async fn register_user(
    state: &AppState,
    nickname: &str,
    email: &str,
) -> cheenhub_contracts::rest::AuthResponse {
    crate::features::auth::application::register(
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

/// Собирает сервер владельца-постороннего и активного участника для проверки маршрута.
async fn member_fixture(
    nickname: &str,
    email: &str,
) -> (AppState, cheenhub_contracts::rest::AuthResponse, Server) {
    let state = state();
    let owner = register_user(
        &state,
        "tier_fixture_owner",
        "tier-fixture-owner@example.com",
    )
    .await;
    let owner_id = Uuid::parse_str(&owner.user.id).expect("owner id should parse");
    let member = register_user(&state, nickname, email).await;
    let member_id = Uuid::parse_str(&member.user.id).expect("member id should parse");
    let server = state
        .server_store
        .insert_server(&owner_id, "Tier Server".to_owned())
        .await
        .expect("server insert should succeed");
    state
        .server_store
        .insert_server_member(&server.id, &member_id)
        .await
        .expect("membership insert should succeed");

    (state, member, server)
}

fn auth_headers(token: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::AUTHORIZATION,
        format!("Bearer {token}")
            .parse()
            .expect("header value should parse"),
    );
    headers
}

async fn active_subscriptions(state: &AppState, server_id: &Uuid, amount: usize) -> Vec<Uuid> {
    let mut payers = Vec::with_capacity(amount);
    for _ in 0..amount {
        let payer = Uuid::new_v4();
        state
            .subscription_store
            .create_active(*server_id, payer, 1_000, "RUB".to_owned())
            .await
            .expect("subscription insert should succeed");
        payers.push(payer);
    }
    payers
}

#[tokio::test]
async fn get_tier_returns_level_and_limits_for_member() {
    let (state, member, server) =
        member_fixture("tier_level0_member", "tier-level0-member@example.com").await;

    let response = get_tier(
        State(state),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
    )
    .await
    .expect("member tier should load");

    let body = response.0;
    assert_eq!(body.level, 0);
    assert_eq!(body.active_subscription_count, 0);
    assert_eq!(
        body.limits,
        ServerLimits {
            audio_bitrate_max_bps: 32_000,
            camera_bitrate_max_bps: 700_000,
            screen_share_bitrate_max_bps: 1_500_000,
        }
    );
}

#[tokio::test]
async fn get_tier_reports_active_count() {
    let (state, member, server) =
        member_fixture("tier_count_member", "tier-count-member@example.com").await;
    let payers = active_subscriptions(&state, &server.id, 3).await;
    state
        .subscription_store
        .cancel_active(&server.id, &payers[2])
        .await
        .expect("cancel should succeed")
        .expect("canceled subscription should exist");

    let response = get_tier(
        State(state),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
    )
    .await
    .expect("member tier should load");

    let body = response.0;
    assert_eq!(body.active_subscription_count, 2);
    assert_eq!(body.level, 1);
    assert_eq!(
        body.limits,
        ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        }
    );
}

#[tokio::test]
async fn get_tier_rejects_non_member() {
    let (state, _member, server) =
        member_fixture("tier_nonmember_member", "tier-nonmember-target@example.com").await;
    let bystander = register_user(
        &state,
        "tier_nonmember_bystander",
        "tier-nonmember-bystander@example.com",
    )
    .await;

    let result = get_tier(
        State(state),
        auth_headers(&bystander.access_token),
        Path(server.id.to_string()),
    )
    .await;

    let error = result.expect_err("non-member must not see the tier");
    // Тело не раскрывает, существует сервер или нет — одинаковое сообщение для обоих случаев.
    let SubscriptionError::NotFound(message) = error else {
        panic!("expected NotFound, got {error:?}");
    };
    assert_eq!(message, "Сервер не найден.");
    assert_eq!(
        SubscriptionError::NotFound(message)
            .into_response()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn get_tier_rejects_bad_uuid_and_missing_auth() {
    let (state, member, server) =
        member_fixture("tier_bad_uuid_member", "tier-bad-uuid-member@example.com").await;

    let result = get_tier(
        State(state.clone()),
        auth_headers(&member.access_token),
        Path("not-a-uuid".to_owned()),
    )
    .await;
    let error = result.expect_err("non-uuid path must be rejected");
    assert!(matches!(error, SubscriptionError::BadRequest(_)));
    assert_eq!(error.into_response().status(), StatusCode::BAD_REQUEST);

    for authorization in [None, Some("Bearer "), Some("Bearer invalid")] {
        let mut headers = HeaderMap::new();
        if let Some(value) = authorization {
            headers.insert(
                axum::http::header::AUTHORIZATION,
                value.parse().expect("header value should parse"),
            );
        }

        let result = get_tier(State(state.clone()), headers, Path(server.id.to_string())).await;

        let error = result.expect_err("missing or malformed auth must be rejected");
        assert!(matches!(error, SubscriptionError::Unauthorized(_)));
    }
}

#[tokio::test]
async fn get_tier_response_has_limits_for_level_two() {
    let (state, member, server) =
        member_fixture("tier_level2_member", "tier-level2-member@example.com").await;
    active_subscriptions(&state, &server.id, 5).await;

    let response = get_tier(
        State(state),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
    )
    .await
    .expect("member tier should load");

    let body = response.0;
    assert_eq!(body.level, 2);
    assert_eq!(body.active_subscription_count, 5);
    assert_eq!(
        body.limits,
        ServerLimits {
            audio_bitrate_max_bps: 64_000,
            camera_bitrate_max_bps: 2_000_000,
            screen_share_bitrate_max_bps: 4_000_000,
        }
    );
}

/// Возвращает ответ временного REST-эндпоинта при успехе; паника при ошибке.
fn expect_ok(response: Response) -> Response {
    assert_eq!(response.status(), StatusCode::OK);
    assert_temporary(&response);
    response
}

/// Гарантия временного заголовка на любом ответе временного REST.
fn assert_temporary(response: &Response) {
    assert_eq!(
        response
            .headers()
            .get("x-temporary")
            .map(|value| value.to_str().unwrap()),
        Some("true")
    );
}

/// Читает JSON-тело ошибки временного REST-эндпоинта.
async fn error_body(response: Response) -> ApiError {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("response body should be readable");
    serde_json::from_slice(&bytes).expect("response body should be valid JSON")
}

/// Читает JSON-тело ответа обработчика подписок.
async fn response_body(response: Response) -> ServerTierResponse {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("response body should be readable");
    serde_json::from_slice(&bytes).expect("response body should be valid JSON")
}

/// Ожидает следующий prepared-конверт и возвращает его.
async fn recv_prepared(
    receiver: &mut tokio::sync::mpsc::Receiver<WebSocketOutbound>,
) -> RealtimeEnvelope {
    let notification = tokio::time::timeout(std::time::Duration::from_secs(2), receiver.recv())
        .await
        .expect("envelope should arrive")
        .expect("envelope sender should stay open");
    match notification {
        WebSocketOutbound::PreparedEnvelope(text) => {
            serde_json::from_str(text.as_str()).expect("prepared envelope should be valid JSON")
        }
        _ => panic!("expected a prepared envelope"),
    }
}

/// Создаёт тело POST-запроса подписки.
fn subscription_request(
    amount_cents: i64,
    currency: Option<&str>,
) -> Result<Json<CreateServerSubscriptionRequest>, axum::extract::rejection::JsonRejection> {
    Ok(Json(CreateServerSubscriptionRequest {
        amount_cents,
        currency: currency.map(str::to_owned),
    }))
}

#[tokio::test]
async fn create_returns_tier_and_temporary_header() {
    let (state, member, server) =
        member_fixture("create_ok_member", "create-ok-member@example.com").await;

    let response = expect_ok(
        create_own_subscription(
            State(state),
            auth_headers(&member.access_token),
            Path(server.id.to_string()),
            subscription_request(1_000, None),
        )
        .await,
    );

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("x-temporary")
            .map(|value| value.to_str().unwrap()),
        Some("true")
    );
    let body = response_body(response).await;
    assert_eq!(body.level, 1);
    assert_eq!(body.active_subscription_count, 1);
    assert_eq!(
        body.limits,
        ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        }
    );
}

#[tokio::test]
async fn create_rejects_invalid_body() {
    let (state, member, server) =
        member_fixture("create_invalid_member", "create-invalid-member@example.com").await;

    let response = create_own_subscription(
        State(state.clone()),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
        subscription_request(0, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_temporary(&response);
    assert_eq!(error_body(response).await.code, "bad_request");

    let response = create_own_subscription(
        State(state.clone()),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
        subscription_request(1_000, Some("rub")),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_temporary(&response);
    assert_eq!(error_body(response).await.code, "bad_request");

    let response = create_own_subscription(
        State(state),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
        subscription_request(10_000_000_000, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_temporary(&response);
    assert_eq!(error_body(response).await.code, "bad_request");
}

#[tokio::test]
async fn create_rejects_non_member_and_nonexistent_server() {
    let (state, _member, server) =
        member_fixture("create_404_member", "create-404-member@example.com").await;
    let bystander = register_user(
        &state,
        "create_404_bystander",
        "create-404-bystander@example.com",
    )
    .await;

    let response = create_own_subscription(
        State(state.clone()),
        auth_headers(&bystander.access_token),
        Path(server.id.to_string()),
        subscription_request(1_000, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_temporary(&response);
    // Тело не раскрывает, существует сервер или нет — одинаковое сообщение для обоих случаев.
    let body = error_body(response).await;
    assert_eq!(body.code, "not_found");
    assert_eq!(body.message, "Сервер не найден.");

    let missing_server_id = Uuid::new_v4();
    let response = create_own_subscription(
        State(state),
        auth_headers(&bystander.access_token),
        Path(missing_server_id.to_string()),
        subscription_request(1_000, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_temporary(&response);
    let body = error_body(response).await;
    assert_eq!(body.code, "not_found");
    assert_eq!(body.message, "Сервер не найден.");
}

#[tokio::test]
async fn create_twice_conflicts() {
    let (state, member, server) =
        member_fixture("create_twice_member", "create-twice-member@example.com").await;

    let first = expect_ok(
        create_own_subscription(
            State(state.clone()),
            auth_headers(&member.access_token),
            Path(server.id.to_string()),
            subscription_request(1_000, None),
        )
        .await,
    );
    assert_eq!(first.status(), StatusCode::OK);

    // Повторное создание отклоняется конфликтом: у пользователя уже есть активная подписка.
    let response = create_own_subscription(
        State(state),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
        subscription_request(1_000, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_temporary(&response);
    let body = error_body(response).await;
    assert_eq!(body.code, "conflict");
}

#[tokio::test]
async fn cancel_returns_updated_tier_and_empty_after_last() {
    let (state, member, server) =
        member_fixture("cancel_ok_member", "cancel-ok-member@example.com").await;

    let _created = expect_ok(
        create_own_subscription(
            State(state.clone()),
            auth_headers(&member.access_token),
            Path(server.id.to_string()),
            subscription_request(1_000, None),
        )
        .await,
    );

    let response = expect_ok(
        cancel_own_subscription(
            State(state.clone()),
            auth_headers(&member.access_token),
            Path(server.id.to_string()),
        )
        .await,
    );

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("x-temporary")
            .map(|value| value.to_str().unwrap()),
        Some("true")
    );
    let body = response_body(response).await;
    // Уровень спадает до нуля после отмены единственной подписки.
    assert_eq!(body.level, 0);
    assert_eq!(body.active_subscription_count, 0);
    assert_eq!(
        body.limits,
        ServerLimits {
            audio_bitrate_max_bps: 32_000,
            camera_bitrate_max_bps: 700_000,
            screen_share_bitrate_max_bps: 1_500_000,
        }
    );

    let response = cancel_own_subscription(
        State(state),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_temporary(&response);
    let body = error_body(response).await;
    assert_eq!(body.code, "not_found");
}

#[tokio::test]
async fn ordinary_server_request_stream_does_not_receive_tier_events() {
    let (state, member, server) = member_fixture("tier_rpc", "tier-rpc@example.com").await;
    let member_id = Uuid::parse_str(&member.user.id).unwrap();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::Server,
            member_id,
            EnvelopeSink::websocket(sender),
        )
        .await;

    let tier =
        crate::features::server_subscriptions::application::tier_for_server(&state, &server.id)
            .await
            .unwrap();
    crate::features::server_subscriptions::realtime::broadcast_server_tier_changed(
        &state,
        &server.id,
        &tier,
        32_000,
        state.server_quality_changes.revision(),
    )
    .await;

    assert!(
        receiver.try_recv().is_err(),
        "одноразовый поток RPC получил событие тарифа"
    );
}

#[tokio::test]
async fn subscription_change_broadcasts_tier_and_audio_bitrate() {
    let (state, member, server) =
        member_fixture("broadcast_member", "broadcast-member@example.com").await;
    let owner_id = state
        .server_store
        .find_server(&server.id)
        .await
        .expect("server lookup should succeed")
        .expect("server should exist")
        .owner_user_id;
    // Stored bitrate выше лимита уровня 0: эффект эффективного битрейта спадает при отмене.
    state
        .server_store
        .update_server_audio_bitrate(&server.id, &owner_id, 64_000)
        .await
        .expect("audio bitrate update should succeed")
        .expect("server should exist");

    let member_id = Uuid::parse_str(&member.user.id).expect("member id should parse");
    let (tier_sender, mut tier_receiver) = tokio::sync::mpsc::channel(8);
    let (audio_sender, mut audio_receiver) = tokio::sync::mpsc::channel(8);
    let tier_stream_id = Uuid::new_v4();
    state
        .realtime_hub
        .register_stream(
            tier_stream_id,
            RealtimeModule::Server,
            member_id,
            EnvelopeSink::websocket(tier_sender),
        )
        .await;
    state
        .realtime_hub
        .set_server_watch(tier_stream_id, server.id, Uuid::nil(), true);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::VoiceChat,
            member_id,
            EnvelopeSink::websocket(audio_sender),
        )
        .await;

    let created = expect_ok(
        create_own_subscription(
            State(state.clone()),
            auth_headers(&member.access_token),
            Path(server.id.to_string()),
            subscription_request(1_000, None),
        )
        .await,
    );
    assert_eq!(response_body(created).await.level, 1);

    let tier_envelope = recv_prepared(&mut tier_receiver).await;
    assert_eq!(tier_envelope.module, RealtimeModule::Server);
    assert_eq!(
        tier_envelope.kind,
        RealtimeKind::Server(ServerKind::ServerTierChanged)
    );
    let tier_payload: ServerTierChanged = serde_json::from_value(tier_envelope.payload).unwrap();
    assert_eq!(tier_payload.server_id, server.id.to_string());
    assert_eq!(tier_payload.level, 1);
    assert_eq!(tier_payload.stored_audio_bitrate_bps, Some(64_000));
    let first_revision = tier_payload.quality_revision.unwrap();
    assert_eq!(tier_payload.active_subscription_count, 1);
    assert_eq!(
        tier_payload.limits,
        ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        }
    );

    let audio_envelope = recv_prepared(&mut audio_receiver).await;
    assert_eq!(audio_envelope.module, RealtimeModule::VoiceChat);
    assert_eq!(
        audio_envelope.kind,
        RealtimeKind::VoiceChat(VoiceChatKind::ServerAudioBitrateUpdated)
    );
    let audio_payload: ServerAudioBitrate = serde_json::from_value(audio_envelope.payload).unwrap();
    assert_eq!(audio_payload.server_id, server.id.to_string());
    assert_eq!(audio_payload.audio_bitrate_bps, 48_000);

    let canceled = expect_ok(
        cancel_own_subscription(
            State(state),
            auth_headers(&member.access_token),
            Path(server.id.to_string()),
        )
        .await,
    );
    assert_eq!(response_body(canceled).await.level, 0);

    let tier_envelope = recv_prepared(&mut tier_receiver).await;
    assert_eq!(tier_envelope.module, RealtimeModule::Server);
    assert_eq!(
        tier_envelope.kind,
        RealtimeKind::Server(ServerKind::ServerTierChanged)
    );
    let tier_payload: ServerTierChanged = serde_json::from_value(tier_envelope.payload).unwrap();
    assert_eq!(tier_payload.level, 0);
    assert_eq!(tier_payload.stored_audio_bitrate_bps, Some(64_000));
    assert!(tier_payload.quality_revision.unwrap() > first_revision);
    assert_eq!(tier_payload.active_subscription_count, 0);

    let audio_envelope = recv_prepared(&mut audio_receiver).await;
    assert_eq!(audio_envelope.module, RealtimeModule::VoiceChat);
    assert_eq!(
        audio_envelope.kind,
        RealtimeKind::VoiceChat(VoiceChatKind::ServerAudioBitrateUpdated)
    );
    let audio_payload: ServerAudioBitrate = serde_json::from_value(audio_envelope.payload).unwrap();
    assert_eq!(audio_payload.audio_bitrate_bps, 32_000);
}

#[tokio::test]
async fn subscription_change_broadcasts_video_limits_when_audio_is_unchanged() {
    let (state, member, server) =
        member_fixture("noaudio_member", "noaudio-member@example.com").await;
    let member_id = Uuid::parse_str(&member.user.id).expect("member id should parse");
    let (tier_sender, mut tier_receiver) = tokio::sync::mpsc::channel(8);
    let (audio_sender, mut audio_receiver) = tokio::sync::mpsc::channel(8);
    let tier_stream_id = Uuid::new_v4();
    state
        .realtime_hub
        .register_stream(
            tier_stream_id,
            RealtimeModule::Server,
            member_id,
            EnvelopeSink::websocket(tier_sender),
        )
        .await;
    state
        .realtime_hub
        .set_server_watch(tier_stream_id, server.id, Uuid::nil(), true);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::VoiceChat,
            member_id,
            EnvelopeSink::websocket(audio_sender),
        )
        .await;

    // Хранимый аудиобитрейт равен лимиту уровня 0; меняются только потолки качества.
    let response = expect_ok(
        create_own_subscription(
            State(state),
            auth_headers(&member.access_token),
            Path(server.id.to_string()),
            subscription_request(1_000, None),
        )
        .await,
    );
    assert_eq!(response_body(response).await.level, 1);

    // Уровень изменился — конверт уровня всегда уходит.
    let tier_envelope = recv_prepared(&mut tier_receiver).await;
    assert_eq!(tier_envelope.module, RealtimeModule::Server);
    let tier_payload: ServerTierChanged = serde_json::from_value(tier_envelope.payload).unwrap();
    assert_eq!(tier_payload.level, 1);

    let quality = recv_prepared(&mut audio_receiver).await;
    assert_eq!(
        quality.kind,
        RealtimeKind::VoiceChat(VoiceChatKind::ServerAudioBitrateUpdated)
    );
    let payload: ServerAudioBitrate = serde_json::from_value(quality.payload).unwrap();
    assert_eq!(payload.audio_bitrate_bps, 32_000);
    assert_eq!(payload.limits, Some(tier_payload.limits));
    assert!(audio_receiver.try_recv().is_err());
}

/// Тело с битым JSON не детализируется наружу и всё равно несёт временный заголовок.
#[tokio::test]
async fn create_with_malformed_body_returns_temporary_bad_request() {
    let (state, member, server) =
        member_fixture("create_malformed_body", "create-malformed-body@example.com").await;

    let request = Request::builder()
        .method("POST")
        .uri(format!("/{}/subscriptions", server.id))
        .header("Authorization", format!("Bearer {}", member.access_token))
        .header("Content-Type", "application/json")
        .body(Body::from("{\"amount_cents\": полмиллиона}"))
        .unwrap();

    let response = crate::features::server_subscriptions::routes(true)
        .with_state(state)
        .oneshot(request)
        .await
        .expect("request should be handled");

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_temporary(&response);
}

mod account_lifecycle;
