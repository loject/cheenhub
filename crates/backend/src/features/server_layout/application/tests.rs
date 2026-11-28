//! Регрессии доставки подтверждённой персональной конфигурации.

use super::*;
use crate::features::auth::infrastructure::InMemoryAuthStore;
use crate::features::auth::security::keys::AuthKeys;
use crate::features::server_subscriptions::infrastructure::InMemoryServerSubscriptionStore;
use crate::features::servers::{application as servers, infrastructure::InMemoryServerStore};
use crate::features::social::infrastructure::InMemorySocialStore;
use crate::features::text_chat::infrastructure::InMemoryTextChatStore;
use crate::realtime::hub::RealtimeHub;
use cheenhub_contracts::{
    realtime::RealtimeModule,
    rest::{CreateServerRequest, RegisterRequest},
    server_layout::{LayoutOperation, MovePosition},
};
use std::{future::Future, sync::Arc, task::Poll, time::Duration};

fn state() -> AppState {
    state_with_store(Arc::new(InMemoryServerStore::default()))
}

fn state_with_store(server_store: Arc<InMemoryServerStore>) -> AppState {
    AppState {
        auth_store: Arc::new(InMemoryAuthStore::default()),
        auth_mailer: Arc::new(crate::features::auth::email::tests::TestAuthMailer::default()),
        host_settings_store: Arc::new(
            crate::features::host_settings::infrastructure::InMemoryHostSettingsStore::default(),
        ),
        host_metrics: Arc::new(
            crate::features::host_settings::metrics_monitor::HostMetricsMonitor::disabled(),
        ),
        host_logs: Arc::new(crate::telemetry::HostLogHub::default()),
        server_store,
        layout_store: Arc::new(Default::default()),
        layout_admission: Arc::new(Default::default()),
        subscription_store: Arc::new(InMemoryServerSubscriptionStore::default()),
        server_quality_changes: Arc::new(Default::default()),
        social_store: Arc::new(InMemorySocialStore::default()),
        text_chat_store: Arc::new(InMemoryTextChatStore::default()),
        chat_attachment_object_store: Arc::new(
            crate::features::text_chat::infrastructure::InMemoryChatAttachmentObjectStore::new(
                "test-chat-images",
            ),
        ),
        image_store: Arc::new(
            crate::features::images::infrastructure::InMemoryImageStore::default(),
        ),
        push_notifications: Arc::new(
            crate::features::push_notifications::application::PushNotifications::disabled(
                Arc::new(InMemoryAuthStore::default()),
            ),
        ),
        image_processing_queue: Arc::new(tokio::sync::Semaphore::new(1)),
        contact_pair_guards: Arc::new(Default::default()),
        voice_presence_store: Arc::new(
            crate::features::voice_chat::infrastructure::InMemoryVoicePresenceStore::default(),
        ),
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

async fn setup() -> (AppState, String, Uuid, LayoutOperationRequest) {
    let state = state();
    let account = auth::register(
        &state,
        RegisterRequest {
            nickname: "layout_delivery".into(),
            email: "layout-delivery@example.com".into(),
            password: "password123".into(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .unwrap();
    for name in ["Первый", "Второй"] {
        servers::create(
            &state,
            &account.access_token,
            CreateServerRequest { name: name.into() },
        )
        .await
        .unwrap();
    }
    let user_id = Uuid::parse_str(&account.user.id).unwrap();
    let (snapshot, _) = process(&state, &account.access_token, None).await.unwrap();
    let server = snapshot.layout.items[0].servers()[0];
    let request = LayoutOperationRequest {
        operation_id: Uuid::new_v4(),
        expected_generation: snapshot.generation,
        expected_revision: snapshot.layout.revision,
        operation: LayoutOperation::MoveServer {
            server,
            position: MovePosition::Last,
        },
    };
    (state, account.access_token, user_id, request)
}

#[tokio::test]
async fn cancelled_layout_request_still_commits_and_notifies_other_device() {
    let (state, token, user_id, operation) = setup().await;
    let (outbound, mut events) = tokio::sync::mpsc::channel(4);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::ServerLayout,
            user_id,
            crate::realtime::EnvelopeSink::websocket(outbound),
        )
        .await;
    let guard = state
        .auth_store
        .lock_account_lifecycle(&user_id)
        .await
        .unwrap();
    let mut request = Box::pin(process(&state, &token, Some(&operation)));

    // Первый poll запускает независимую задачу, удерживаемая блокировка не даёт ей записать данные.
    std::future::poll_fn(|cx| {
        assert!(request.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    drop(request);
    assert!(events.try_recv().is_err());
    drop(guard);

    assert!(
        tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
            .is_some()
    );
    let (snapshot, _) = process(&state, &token, None).await.unwrap();
    assert_eq!(snapshot.layout.revision, operation.expected_revision + 1);
    let LayoutOperation::MoveServer { server, .. } = operation.operation else {
        unreachable!()
    };
    assert_eq!(snapshot.layout.items.last().unwrap().servers(), &[server]);
}

#[tokio::test]
async fn exhausted_user_capacity_rejects_operation_without_changing_layout() {
    let (state, token, user_id, operation) = setup().await;
    let mut permits = Vec::new();
    while let Ok(permit) = state.layout_admission.try_reserve(user_id) {
        permits.push(permit);
    }

    let result = process(&state, &token, Some(&operation)).await;

    assert!(matches!(result, Err(AuthError::RateLimited(_))));
    drop(permits);
    let (snapshot, _) = process(&state, &token, None).await.unwrap();
    assert_eq!(snapshot.layout.revision, operation.expected_revision);
}

#[tokio::test]
async fn repeated_applied_operation_republishes_without_advancing_revision() {
    let (state, token, user_id, operation) = setup().await;
    let (applied, status) = process(&state, &token, Some(&operation)).await.unwrap();
    assert_eq!(status, Some(LayoutOperationStatus::Applied));
    let (outbound, mut events) = tokio::sync::mpsc::channel(4);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::ServerLayout,
            user_id,
            crate::realtime::EnvelopeSink::websocket(outbound),
        )
        .await;

    let (repeated, status) = process(&state, &token, Some(&operation)).await.unwrap();

    assert_eq!(status, Some(LayoutOperationStatus::AlreadyApplied));
    assert_eq!(applied, repeated);
    assert!(
        tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn large_layout_publishes_compact_reload_without_discarding_membership() {
    use cheenhub_contracts::{
        realtime::{RealtimeEnvelope, RealtimeKind, ServerLayoutKind},
        server_layout::MAX_LAYOUT_BYTES,
    };
    let state = state();
    let user_id = Uuid::new_v4();
    let ids = (0..10_000).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
    let (snapshot, _, _) = state
        .layout_store
        .process(user_id, &ids, None, &state.layout_admission)
        .await
        .unwrap();
    assert!(serde_json::to_vec(&snapshot).unwrap().len() > MAX_LAYOUT_BYTES);
    let (outbound, mut events) = tokio::sync::mpsc::channel(4);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::ServerLayout,
            user_id,
            crate::realtime::EnvelopeSink::websocket(outbound),
        )
        .await;
    let (other_outbound, mut other_events) = tokio::sync::mpsc::channel(4);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::ServerLayout,
            Uuid::new_v4(),
            crate::realtime::EnvelopeSink::websocket(other_outbound),
        )
        .await;

    super::super::realtime::publish(&state, user_id, &snapshot).await;

    let event = events.try_recv().unwrap();
    let envelope: RealtimeEnvelope = match event {
        crate::realtime::WebSocketOutbound::Envelope(envelope) => envelope,
        crate::realtime::WebSocketOutbound::PreparedEnvelope(text) => {
            serde_json::from_str(text.as_str()).unwrap()
        }
        crate::realtime::WebSocketOutbound::Datagram(_) => panic!("ожидалось надёжное событие"),
    };
    assert_eq!(
        envelope.kind,
        RealtimeKind::ServerLayout(ServerLayoutKind::ServerLayoutInvalidated)
    );
    assert!(envelope.payload.is_null());
    assert!(other_events.try_recv().is_err());
    let (saved, _, _) = state
        .layout_store
        .process(user_id, &ids, None, &state.layout_admission)
        .await
        .unwrap();
    assert_eq!(saved, snapshot);
    assert_eq!(saved.layout.items.len(), ids.len());
}

#[tokio::test]
async fn committed_operation_can_be_replayed_when_mutation_budget_is_exhausted() {
    let (state, token, user_id, operation) = setup().await;
    let (applied, status) = process(&state, &token, Some(&operation)).await.unwrap();
    assert_eq!(status, Some(LayoutOperationStatus::Applied));
    while state.layout_admission.try_mutation(user_id).is_ok() {}
    let mut fresh = operation.clone();
    fresh.operation_id = Uuid::new_v4();
    fresh.expected_revision = applied.layout.revision;

    let result = process(&state, &token, Some(&fresh)).await;
    let (replayed, status) = process(&state, &token, Some(&operation)).await.unwrap();

    assert!(matches!(result, Err(AuthError::RateLimited(_))));
    assert_eq!(status, Some(LayoutOperationStatus::AlreadyApplied));
    assert_eq!(applied, replayed);
}

#[tokio::test]
async fn committed_layout_acknowledgement_does_not_wait_for_slow_publication() {
    let (state, token, _, _) = setup().await;
    let (snapshot, _) = process(&state, &token, None).await.unwrap();
    let (reply, result) = tokio::sync::oneshot::channel();
    let (release, blocked) = tokio::sync::oneshot::channel::<()>();
    let expected = snapshot.clone();
    let task = tokio::spawn(acknowledge_then_publish(
        reply,
        snapshot,
        Some(LayoutOperationStatus::Applied),
        async move {
            blocked.await.unwrap();
        },
    ));

    let (actual, status) = tokio::time::timeout(Duration::from_secs(1), result)
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(status, Some(LayoutOperationStatus::Applied));
    assert!(!task.is_finished());
    release.send(()).unwrap();
    task.await.unwrap();
}
