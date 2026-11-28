use super::*;

#[tokio::test]
#[ignore = "Нужна отдельная PostgreSQL cheenhub_layout_test с миграциями и CHEENHUB_LAYOUT_TEST_DATABASE_URL. Запускать отдельно."]
async fn initial_room_failure_rolls_back_server_creation() {
    use crate::features::auth::infrastructure::PostgresAuthStore;
    use crate::features::servers::infrastructure::PostgresServerStore;
    use sea_orm::ConnectionTrait;

    let url = std::env::var("CHEENHUB_LAYOUT_TEST_DATABASE_URL").unwrap();
    assert_eq!(
        url::Url::parse(&url).unwrap().path(),
        "/cheenhub_layout_test"
    );
    let db = sea_orm::Database::connect(url).await.unwrap();
    let current_database = db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            "SELECT current_database() AS name".to_owned(),
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        current_database.try_get::<String>("", "name").unwrap(),
        "cheenhub_layout_test"
    );
    let mut state = state();
    state.auth_store = Arc::new(PostgresAuthStore::new(db.clone()));
    state.server_store = Arc::new(PostgresServerStore::new(db.clone()));
    let marker = Uuid::new_v4().simple().to_string();
    let owner = auth_application::register(
        &state,
        RegisterRequest {
            nickname: format!("layout_{}", &marker[..16]),
            email: format!("{marker}@example.test"),
            password: "password123".into(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .unwrap();
    db.execute_unprepared(
        "ALTER TABLE server_rooms ADD CONSTRAINT test_reject_initial_room CHECK (name <> 'общий') NOT VALID",
    ).await.unwrap();

    let result = create(
        &state,
        &owner.access_token,
        CreateServerRequest {
            name: "Проверка отката".into(),
        },
    )
    .await;
    db.execute_unprepared("ALTER TABLE server_rooms DROP CONSTRAINT test_reject_initial_room")
        .await
        .unwrap();
    let catalog = list(&state, &owner.access_token).await.unwrap();

    assert!(matches!(result, Err(ServerError::Internal(_))));
    assert!(catalog.servers.is_empty(), "{:?}", catalog.servers);
}

#[tokio::test]
async fn creates_and_lists_servers_for_current_user() {
    let state = state();
    let auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "cheenhero".to_owned(),
            email: "hero@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("registration should succeed");

    let created = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "  Dev Server  ".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");
    let listed = list(&state, &auth.access_token)
        .await
        .expect("server list should succeed");

    assert_eq!(created.server.name, "Dev Server");
    assert_eq!(listed.servers, vec![created.server]);
}

#[tokio::test]
async fn new_server_has_default_room() {
    let state = state();
    let auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "room_owner".to_owned(),
            email: "room-owner@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("registration should succeed");
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Rooms".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");

    let rooms = list_rooms(&state, &auth.access_token, server.server.id)
        .await
        .expect("room list should load");

    assert_eq!(rooms.rooms.len(), 1);
    assert_eq!(rooms.rooms[0].name, "общий");
    assert_eq!(rooms.rooms[0].kind, ServerRoomKind::TextAndVoice);
    assert_eq!(rooms.rooms[0].position, 0);
    assert_eq!(
        rooms.rooms[0].write_access.mode,
        ServerRoomWriteAccessMode::AllMembers
    );
    assert!(rooms.rooms[0].can_write);
}

#[tokio::test]
async fn active_member_can_list_rooms_but_non_member_cannot() {
    let state = state();
    let owner_auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "rooms_access_owner".to_owned(),
            email: "rooms-access-owner@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("owner registration should succeed");
    let guest_auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "rooms_access_guest".to_owned(),
            email: "rooms-access-guest@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("guest registration should succeed");
    let outsider_auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "rooms_access_outsider".to_owned(),
            email: "rooms-access-outsider@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("outsider registration should succeed");
    let server = create(
        &state,
        &owner_auth.access_token,
        CreateServerRequest {
            name: "Readable Rooms".to_owned(),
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
    .expect("invite should be created");

    let denied = list_rooms(
        &state,
        &outsider_auth.access_token,
        server.server.id.clone(),
    )
    .await
    .expect_err("outsider should not list rooms");
    accept_invite(&state, &guest_auth.access_token, invite.code)
        .await
        .expect("guest should join");
    let rooms = list_rooms(&state, &guest_auth.access_token, server.server.id)
        .await
        .expect("member should list rooms");

    assert!(matches!(denied, ServerError::NotFound(_)));
    assert_eq!(rooms.rooms.len(), 1);
}

#[tokio::test]
async fn owner_can_create_update_and_delete_room() {
    let state = state();
    let auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "room_crud_owner".to_owned(),
            email: "room-crud-owner@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("registration should succeed");
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Crud Rooms".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");

    let created = create_room(
        &state,
        &auth.access_token,
        server.server.id.clone(),
        CreateServerRoomRequest {
            name: "  x  ".to_owned(),
            kind: ServerRoomKind::Text,
            write_access: ServerRoomWriteAccess::default(),
        },
    )
    .await
    .expect("room creation should succeed");
    let updated = update_room(
        &state,
        &auth.access_token,
        server.server.id.clone(),
        created.room.id.clone(),
        UpdateServerRoomRequest {
            name: "Voice".to_owned(),
            kind: ServerRoomKind::Voice,
            write_access: ServerRoomWriteAccess::default(),
        },
    )
    .await
    .expect("room update should succeed");
    delete_room(
        &state,
        &auth.access_token,
        server.server.id.clone(),
        updated.room.id.clone(),
    )
    .await
    .expect("room deletion should succeed");
    let rooms = list_rooms(&state, &auth.access_token, server.server.id)
        .await
        .expect("room list should load");

    assert_eq!(created.room.name, "x");
    assert_eq!(created.room.kind, ServerRoomKind::Text);
    assert_eq!(created.room.position, 1);
    assert!(created.room.can_write);
    assert_eq!(updated.room.name, "Voice");
    assert_eq!(updated.room.kind, ServerRoomKind::Voice);
    assert_eq!(
        updated.room.write_access.mode,
        ServerRoomWriteAccessMode::AllMembers
    );
    assert_eq!(rooms.rooms.len(), 1);
    assert_eq!(rooms.rooms[0].name, "общий");
}

#[tokio::test]
async fn non_owner_member_cannot_mutate_rooms() {
    let state = state();
    let owner_auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "room_mutation_owner".to_owned(),
            email: "room-mutation-owner@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("owner registration should succeed");
    let guest_auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "room_mutation_guest".to_owned(),
            email: "room-mutation-guest@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("guest registration should succeed");
    let server = create(
        &state,
        &owner_auth.access_token,
        CreateServerRequest {
            name: "Locked Rooms".to_owned(),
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
    .expect("invite should be created");
    accept_invite(&state, &guest_auth.access_token, invite.code)
        .await
        .expect("guest should join");
    let rooms = list_rooms(&state, &guest_auth.access_token, server.server.id.clone())
        .await
        .expect("member should list rooms");
    let room_id = rooms.rooms[0].id.clone();

    let create_error = create_room(
        &state,
        &guest_auth.access_token,
        server.server.id.clone(),
        CreateServerRoomRequest {
            name: "Denied".to_owned(),
            kind: ServerRoomKind::Text,
            write_access: ServerRoomWriteAccess::default(),
        },
    )
    .await
    .expect_err("member room creation should fail");
    let update_error = update_room(
        &state,
        &guest_auth.access_token,
        server.server.id.clone(),
        room_id.clone(),
        UpdateServerRoomRequest {
            name: "Denied".to_owned(),
            kind: ServerRoomKind::Voice,
            write_access: ServerRoomWriteAccess::default(),
        },
    )
    .await
    .expect_err("member room update should fail");
    let delete_error = delete_room(&state, &guest_auth.access_token, server.server.id, room_id)
        .await
        .expect_err("member room deletion should fail");

    assert!(matches!(create_error, ServerError::NotFound(_)));
    assert!(matches!(update_error, ServerError::NotFound(_)));
    assert!(matches!(delete_error, ServerError::NotFound(_)));
}

#[tokio::test]
async fn cannot_delete_last_room() {
    let state = state();
    let auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "last_room_owner".to_owned(),
            email: "last-room-owner@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("registration should succeed");
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Last Room".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");
    let rooms = list_rooms(&state, &auth.access_token, server.server.id.clone())
        .await
        .expect("room list should load");

    let error = delete_room(
        &state,
        &auth.access_token,
        server.server.id,
        rooms.rooms[0].id.clone(),
    )
    .await
    .expect_err("last room deletion should fail");

    assert!(matches!(error, ServerError::BadRequest(_)));
}

#[tokio::test]
async fn room_flows_reject_invalid_ids_and_names() {
    let state = state();
    let auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "invalid_room_owner".to_owned(),
            email: "invalid-room-owner@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("registration should succeed");
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Invalid Rooms".to_owned(),
        },
    )
    .await
    .expect("server creation should succeed");

    let invalid_server_id = list_rooms(&state, &auth.access_token, "not-a-uuid".to_owned())
        .await
        .expect_err("invalid server id should fail");
    let invalid_room_id = update_room(
        &state,
        &auth.access_token,
        server.server.id.clone(),
        "not-a-uuid".to_owned(),
        UpdateServerRoomRequest {
            name: "Room".to_owned(),
            kind: ServerRoomKind::Text,
            write_access: ServerRoomWriteAccess::default(),
        },
    )
    .await
    .expect_err("invalid room id should fail");
    let invalid_name = create_room(
        &state,
        &auth.access_token,
        server.server.id,
        CreateServerRoomRequest {
            name: " ".to_owned(),
            kind: ServerRoomKind::Text,
            write_access: ServerRoomWriteAccess::default(),
        },
    )
    .await
    .expect_err("invalid room name should fail");

    assert!(matches!(invalid_server_id, ServerError::BadRequest(_)));
    assert!(matches!(invalid_room_id, ServerError::BadRequest(_)));
    assert!(matches!(invalid_name, ServerError::BadRequest(_)));
}

#[tokio::test]
async fn lists_only_current_users_servers() {
    let state = state();
    let first_auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "first_user".to_owned(),
            email: "first@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("first registration should succeed");
    let second_auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "second_user".to_owned(),
            email: "second@example.com".to_owned(),
            password: "password123".to_owned(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .expect("second registration should succeed");

    let first_server = create(
        &state,
        &first_auth.access_token,
        CreateServerRequest {
            name: "First".to_owned(),
        },
    )
    .await
    .expect("first server should be created");
    create(
        &state,
        &second_auth.access_token,
        CreateServerRequest {
            name: "Second".to_owned(),
        },
    )
    .await
    .expect("second server should be created");

    let listed = list(&state, &first_auth.access_token)
        .await
        .expect("server list should succeed");

    assert_eq!(listed.servers, vec![first_server.server]);
}

#[tokio::test]
async fn list_rejects_invalid_access_token() {
    let state = state();

    assert!(list(&state, "not-a-token").await.is_err());
}

#[tokio::test]
async fn deleting_room_removes_media_routes_and_notifies_its_participants() {
    use crate::features::voice_chat::infrastructure::VoicePresenceTargetKind;
    use crate::realtime::{EnvelopeSink, WebSocketOutbound};
    use cheenhub_contracts::realtime::{
        JoinVoiceRoom, RealtimeEnvelope, RealtimeModule, VoiceRoomSnapshot,
    };

    let state = state();
    let auth = auth_application::register(
        &state,
        RegisterRequest {
            nickname: "delete_room_owner".into(),
            email: "delete-room-owner@example.com".into(),
            password: "password123".into(),
            accepts_terms: true,
            accepts_personal_data: true,
        },
    )
    .await
    .unwrap();
    let user_id = Uuid::parse_str(&auth.user.id).unwrap();
    let server = create(
        &state,
        &auth.access_token,
        CreateServerRequest {
            name: "Voice".into(),
        },
    )
    .await
    .unwrap()
    .server;
    let room = create_room(
        &state,
        &auth.access_token,
        server.id.clone(),
        CreateServerRoomRequest {
            name: "voice".into(),
            kind: ServerRoomKind::Voice,
            write_access: Default::default(),
        },
    )
    .await
    .unwrap()
    .room;
    let (stream_id, session_id) = (Uuid::new_v4(), Uuid::new_v4());
    state
        .realtime_hub
        .register_test_session_with_id(session_id, user_id, Uuid::new_v4())
        .await;
    let request: JoinVoiceRoom =
        serde_json::from_value(serde_json::json!({"server_id":server.id, "room_id":room.id}))
            .unwrap();
    crate::features::voice_chat::application::join_room(
        &state, stream_id, session_id, &auth.user, &user_id, request,
    )
    .await
    .unwrap();
    let (outbound, mut notifications) = tokio::sync::mpsc::channel(2);
    state
        .realtime_hub
        .register_stream(
            stream_id,
            RealtimeModule::VoiceChat,
            user_id,
            EnvelopeSink::websocket(outbound),
        )
        .await;

    delete_room(
        &state,
        &auth.access_token,
        server.id.clone(),
        room.id.clone(),
    )
    .await
    .unwrap();

    assert!(
        state
            .voice_presence_store
            .media_route_for_session(
                VoicePresenceTargetKind::Server,
                &Uuid::parse_str(&room.id).unwrap(),
                &session_id,
                &user_id
            )
            .is_none()
    );
    let WebSocketOutbound::PreparedEnvelope(json) = notifications
        .try_recv()
        .expect("ожидался снимок участников")
    else {
        panic!("ожидался конверт")
    };
    let event: RealtimeEnvelope = serde_json::from_str(json.as_str()).unwrap();
    let snapshot: VoiceRoomSnapshot = serde_json::from_value(event.payload).unwrap();
    assert_eq!(snapshot.server_id, server.id);
    assert_eq!(snapshot.room_id, room.id);
    assert!(snapshot.participants.is_empty());
}
