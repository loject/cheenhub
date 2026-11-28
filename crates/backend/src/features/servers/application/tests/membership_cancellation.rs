//! Независимость выхода, публикации ролей и согласования персонального списка.

use super::*;
use crate::realtime::WebSocketOutbound;
use cheenhub_contracts::realtime::RealtimeModule;
use std::{future::Future, task::Poll, time::Duration};
use tokio::sync::mpsc::Receiver;

async fn setup() -> (
    AppState,
    String,
    Uuid,
    Uuid,
    Receiver<WebSocketOutbound>,
    Receiver<WebSocketOutbound>,
) {
    let state = state();
    let owner = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "cancel_owner".into(),
            email: "cancel-owner@example.com".into(),
            password: "password123".into(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .unwrap();
    let member = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "cancel_member".into(),
            email: "cancel-member@example.com".into(),
            password: "password123".into(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .unwrap();
    let server = create(
        &state,
        &owner.access_token,
        CreateServerRequest {
            name: "Отмена выхода".into(),
        },
    )
    .await
    .unwrap()
    .server;
    let invite = create_invite(
        &state,
        &owner.access_token,
        server.id.clone(),
        CreateServerInviteRequest {
            max_uses: Some(5),
            expires_in_days: Some(3),
        },
    )
    .await
    .unwrap();
    let user_id = Uuid::parse_str(&member.user.id).unwrap();
    let server_id = Uuid::parse_str(&server.id).unwrap();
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
    accept_invite(&state, &member.access_token, invite.code)
        .await
        .unwrap();
    assert_layout_events(&mut events).await;
    let (role_outbound, role_events) = tokio::sync::mpsc::channel(4);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::TextChat,
            Uuid::parse_str(&owner.user.id).unwrap(),
            crate::realtime::EnvelopeSink::websocket(role_outbound),
        )
        .await;
    (
        state,
        member.access_token,
        user_id,
        server_id,
        events,
        role_events,
    )
}

#[tokio::test]
async fn kick_revokes_voice_routes_before_returning() {
    use crate::features::voice_chat::infrastructure::{VoicePresence, VoicePresenceTargetKind};
    use cheenhub_contracts::realtime::{KickServerMember, VoiceDeviceKind};

    let (state, _, user_id, server_id, _, _) = setup().await;
    let owner_id = state
        .server_store
        .find_server(&server_id)
        .await
        .unwrap()
        .unwrap()
        .owner_user_id;
    let room_id = state
        .server_store
        .list_server_rooms(&server_id)
        .await
        .unwrap()[0]
        .id;
    let connections = [
        (user_id, Uuid::new_v4()),
        (user_id, Uuid::new_v4()),
        (owner_id, Uuid::new_v4()),
    ];
    for (participant_id, session_id) in connections {
        state
            .voice_presence_store
            .join(VoicePresence {
                video_limits: None,
                microphone_budget: Default::default(),
                microphone_enabled: true,
                output_muted: false,
                realtime_stream_id: session_id,
                session_id,
                auth_session_id: session_id,
                device_kind: VoiceDeviceKind::Desktop,
                voice_protocol_version: 6,
                target_kind: VoicePresenceTargetKind::Server,
                server_id,
                room_id,
                user_id: participant_id,
                nickname: "voice_member".into(),
                avatar_url: None,
                joined_at: chrono::Utc::now(),
            })
            .await;
    }

    kick_server_member(
        &state,
        &owner_id,
        KickServerMember {
            server_id: server_id.to_string(),
            user_id: user_id.to_string(),
            exclusion_duration_seconds: None,
        },
    )
    .await
    .unwrap();

    for (participant_id, session_id) in connections {
        let route = state.voice_presence_store.media_route_for_session(
            VoicePresenceTargetKind::Server,
            &room_id,
            &session_id,
            &participant_id,
        );
        assert_eq!(route.is_some(), participant_id == owner_id, "{session_id}");
    }
}

#[tokio::test]
async fn leave_returns_and_publishes_roles_while_layout_is_locked() {
    let (state, token, user_id, server_id, mut events, mut role_events) = setup().await;
    let guard = state
        .auth_store
        .lock_account_lifecycle(&user_id)
        .await
        .unwrap();

    let response = tokio::time::timeout(
        Duration::from_secs(5),
        leave(&state, &token, server_id.to_string()),
    )
    .await
    .expect("выход не должен ждать раскладку")
    .unwrap();

    assert_eq!(response, user_id);
    assert!(
        state
            .server_store
            .find_active_server_member(&server_id, &user_id)
            .await
            .unwrap()
            .is_none()
    );
    assert_roles_changed(&mut role_events, server_id, user_id).await;
    assert!(events.try_recv().is_err());
    drop(guard);
    assert_layout_events(&mut events).await;
}

#[tokio::test]
async fn cancelled_leave_still_publishes_membership_change() {
    let (state, token, user_id, server_id, mut events, mut role_events) = setup().await;
    let guard = state
        .auth_store
        .lock_account_lifecycle(&user_id)
        .await
        .unwrap();
    let mut request = Box::pin(leave(&state, &token, server_id.to_string()));
    // В in-memory хранилище первый poll запускает независимую задачу до получения ответа.
    std::future::poll_fn(|cx| {
        assert!(request.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    drop(request);

    assert_roles_changed(&mut role_events, server_id, user_id).await;
    assert!(
        state
            .server_store
            .find_active_server_member(&server_id, &user_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(events.try_recv().is_err());
    drop(guard);
    assert_layout_events(&mut events).await;
}

#[tokio::test]
async fn invite_acceptance_returns_before_blocked_layout_reconciliation() {
    let state = state();
    let owner = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "join_layout_owner".into(),
            email: "join-layout-owner@example.com".into(),
            password: "password123".into(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .unwrap();
    let member = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "join_layout_member".into(),
            email: "join-layout-member@example.com".into(),
            password: "password123".into(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .unwrap();
    let server = create(
        &state,
        &owner.access_token,
        CreateServerRequest {
            name: "Вступление".into(),
        },
    )
    .await
    .unwrap()
    .server;
    let invite = create_invite(
        &state,
        &owner.access_token,
        server.id.clone(),
        CreateServerInviteRequest {
            max_uses: None,
            expires_in_days: None,
        },
    )
    .await
    .unwrap();
    let user_id = Uuid::parse_str(&member.user.id).unwrap();
    let server_id = Uuid::parse_str(&server.id).unwrap();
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

    let response = tokio::time::timeout(
        Duration::from_secs(2),
        accept_invite(&state, &member.access_token, invite.code),
    )
    .await
    .expect("вступление не должно ждать раскладку")
    .unwrap();

    assert!(!response.already_member);
    assert_eq!(response.server.id, server.id);
    assert!(
        state
            .server_store
            .find_active_server_member(&server_id, &user_id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(events.try_recv().is_err());
    drop(guard);
    assert_layout_events(&mut events).await;
}

#[tokio::test]
async fn creation_cancelled_while_waiting_for_lifecycle_does_not_create_server() {
    let state = state();
    let owner = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "create_layout_owner".into(),
            email: "create-layout-owner@example.com".into(),
            password: "password123".into(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .unwrap();
    let user_id = Uuid::parse_str(&owner.user.id).unwrap();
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
    let mut request = Box::pin(create(
        &state,
        &owner.access_token,
        CreateServerRequest {
            name: "Отмена создания".into(),
        },
    ));

    std::future::poll_fn(|cx| {
        assert!(request.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    drop(request);
    drop(guard);

    let listed = list(&state, &owner.access_token).await.unwrap();
    assert!(listed.servers.is_empty());
    assert!(
        tokio::time::timeout(Duration::from_millis(100), events.recv())
            .await
            .is_err()
    );

    create(
        &state,
        &owner.access_token,
        CreateServerRequest {
            name: "Отмена создания".into(),
        },
    )
    .await
    .unwrap();
    assert_layout_events(&mut events).await;
    let listed = list(&state, &owner.access_token).await.unwrap();
    assert_eq!(listed.servers.len(), 1);
    assert_eq!(listed.servers[0].name, "Отмена создания");
}

async fn assert_layout_events(events: &mut Receiver<WebSocketOutbound>) {
    tokio::time::timeout(Duration::from_secs(5), async {
        assert!(events.recv().await.is_some());
        assert!(events.recv().await.is_some());
    })
    .await
    .expect("снимок и уведомление должны прийти после освобождения блокировки");
}

async fn assert_roles_changed(
    role_events: &mut Receiver<WebSocketOutbound>,
    server_id: Uuid,
    user_id: Uuid,
) {
    let event = tokio::time::timeout(Duration::from_secs(5), role_events.recv())
        .await
        .unwrap()
        .expect("изменение ролей должно прийти независимо от согласования раскладки");
    let envelope: cheenhub_contracts::realtime::RealtimeEnvelope = match event {
        WebSocketOutbound::Envelope(envelope) => envelope,
        WebSocketOutbound::PreparedEnvelope(text) => serde_json::from_str(text.as_str()).unwrap(),
        WebSocketOutbound::Datagram(_) => panic!("ожидалось надёжное событие"),
    };
    assert_eq!(
        envelope.kind,
        cheenhub_contracts::realtime::RealtimeKind::TextChat(
            cheenhub_contracts::realtime::TextChatKind::AuthorRolesChanged
        )
    );
    let payload: cheenhub_contracts::realtime::AuthorRolesChanged =
        serde_json::from_value(envelope.payload).unwrap();
    assert_eq!(payload.server_id, server_id.to_string());
    assert_eq!(payload.user_id, Some(user_id.to_string()));
    assert!(payload.roles.is_none());
}
