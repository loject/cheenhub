use super::*;
use uuid::Uuid;

#[test]
fn voice_microphone_choice_defaults_for_legacy_peers_and_preserves_explicit_mute() {
    let legacy = serde_json::json!({
        "session_id": Uuid::new_v4().to_string(),
        "user_id": "participant", "nickname": "Участник", "avatar_url": null, "joined_at": "",
    });
    let participant: VoiceRoomParticipant = serde_json::from_value(legacy.clone()).unwrap();
    assert!(participant.microphone_enabled);
    let mut muted = legacy;
    muted["microphone_enabled"] = serde_json::json!(false);
    let participant: VoiceRoomParticipant = serde_json::from_value(muted).unwrap();
    assert!(!participant.microphone_enabled);
    let join: JoinVoiceRoom = serde_json::from_value(serde_json::json!({
        "server_id": "server", "room_id": "room",
    }))
    .unwrap();
    assert!(join.microphone_enabled);
    let direct: JoinDirectMessageVoiceRoom = serde_json::from_value(serde_json::json!({
        "conversation_id": "conversation", "microphone_enabled": false,
    }))
    .unwrap();
    assert!(!direct.microphone_enabled);
}

mod author_roles;
mod direct_messages;
mod multi_device_voice;
mod social_list;

#[test]
fn output_muted_defaults_for_legacy_participants_and_round_trips_updates() {
    let legacy = serde_json::json!({
        "session_id": Uuid::new_v4().to_string(),
        "user_id": "participant", "nickname": "Участник", "avatar_url": null, "joined_at": "",
    });
    let participant: VoiceRoomParticipant = serde_json::from_value(legacy.clone()).unwrap();
    assert!(!participant.output_muted);

    let mut muted = legacy;
    muted["output_muted"] = serde_json::json!(true);
    let participant: VoiceRoomParticipant = serde_json::from_value(muted).unwrap();
    assert!(participant.output_muted);

    let request = SetVoiceOutputState {
        room_id: "room".to_owned(),
        output_muted: true,
    };
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::VoiceChat,
        RealtimeKind::VoiceChat(VoiceChatKind::SetOutputState),
        Some(Uuid::new_v4()),
        request.clone(),
    )
    .unwrap();
    assert!(envelope.has_matching_module_kind());
    let decoded: SetVoiceOutputState = serde_json::from_value(envelope.payload).unwrap();
    assert_eq!(decoded, request);
}

#[test]
fn typing_kinds_resolve_to_their_owning_module() {
    // Оба модуля используют одинаковое имя вида `start_typing`, поэтому
    // проверка пары модуль/вид не должна путать комнату с личным диалогом.
    let room = RealtimeEnvelope::new(
        RealtimeModule::TextChat,
        RealtimeKind::TextChat(TextChatKind::StartTyping),
        None,
        StartTyping {
            server_id: Uuid::new_v4().to_string(),
            room_id: Uuid::new_v4().to_string(),
        },
    )
    .expect("payload serializes");
    let direct_message = RealtimeEnvelope::new(
        RealtimeModule::Social,
        RealtimeKind::Social(SocialKind::StartDirectMessageTyping),
        None,
        StartDirectMessageTyping {
            conversation_id: Uuid::new_v4().to_string(),
        },
    )
    .expect("payload serializes");

    let decoded_room: RealtimeEnvelope =
        serde_json::from_str(&serde_json::to_string(&room).expect("serializes"))
            .expect("room envelope decodes");
    let decoded_direct_message: RealtimeEnvelope =
        serde_json::from_str(&serde_json::to_string(&direct_message).expect("serializes"))
            .expect("direct message envelope decodes");

    assert!(decoded_room.has_matching_module_kind());
    assert_eq!(
        decoded_room.kind,
        RealtimeKind::TextChat(TextChatKind::StartTyping)
    );
    assert!(decoded_direct_message.has_matching_module_kind());
    assert_eq!(
        decoded_direct_message.kind,
        RealtimeKind::Social(SocialKind::StartDirectMessageTyping)
    );
}

#[test]
fn typing_changed_events_round_trip_for_both_targets() {
    let author = TypingAuthor {
        user_id: Uuid::new_v4().to_string(),
        nickname: "печатает".to_owned(),
        avatar_url: None,
    };
    let room = TypingChanged {
        server_id: Uuid::new_v4().to_string(),
        room_id: Uuid::new_v4().to_string(),
        author: author.clone(),
        is_typing: true,
    };
    let direct_message = DirectMessageTypingChanged {
        conversation_id: Uuid::new_v4().to_string(),
        author,
        is_typing: false,
    };

    let decoded_room: TypingChanged =
        serde_json::from_value(serde_json::to_value(&room).expect("serializes"))
            .expect("room typing event decodes");
    let decoded_direct_message: DirectMessageTypingChanged =
        serde_json::from_value(serde_json::to_value(&direct_message).expect("serializes"))
            .expect("direct message typing event decodes");

    assert_eq!(decoded_room, room);
    assert_eq!(decoded_direct_message, direct_message);
}

#[test]
fn envelope_round_trips_uuid_and_typed_kind() {
    let request_id = Uuid::new_v4();
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Network,
        RealtimeKind::Network(NetworkKind::Ping),
        Some(request_id),
        Ping { sent_at_ms: 42 },
    )
    .expect("payload serializes");

    let json = serde_json::to_string(&envelope).expect("envelope serializes");
    assert!(json.contains("\"module\":\"network\""));
    assert!(json.contains("\"kind\":\"ping\""));
    let decoded: RealtimeEnvelope = serde_json::from_str(&json).expect("envelope decodes");

    assert_eq!(decoded.request_id, Some(request_id));
    assert_eq!(decoded.kind, RealtimeKind::Network(NetworkKind::Ping));
    assert!(decoded.has_matching_module_kind());
}

#[test]
fn module_kind_mismatch_is_detected() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Control,
        RealtimeKind::Network(NetworkKind::Ping),
        None,
        Ping { sent_at_ms: 42 },
    )
    .expect("payload serializes");

    assert!(!envelope.has_matching_module_kind());
}

#[test]
fn text_chat_envelope_round_trips() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::TextChat,
        RealtimeKind::TextChat(TextChatKind::LoadRoomHistory),
        Some(Uuid::new_v4()),
        LoadRoomHistory {
            server_id: Uuid::new_v4().to_string(),
            room_id: Uuid::new_v4().to_string(),
            before_message_id: None,
        },
    )
    .expect("payload serializes");

    let json = serde_json::to_string(&envelope).expect("envelope serializes");
    assert!(json.contains("\"module\":\"text_chat\""));
    assert!(json.contains("\"kind\":\"load_room_history\""));
    let decoded: RealtimeEnvelope = serde_json::from_str(&json).expect("envelope decodes");

    assert_eq!(
        decoded.kind,
        RealtimeKind::TextChat(TextChatKind::LoadRoomHistory)
    );
    assert!(decoded.has_matching_module_kind());
}

#[test]
fn voice_video_stream_ended_envelope_round_trips() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::VoiceChat,
        RealtimeKind::VoiceChat(VoiceChatKind::VideoStreamEnded),
        None,
        VoiceVideoStreamEnded {
            session_id: Uuid::new_v4().to_string(),
            audio_track_id: None,
            server_id: Uuid::new_v4().to_string(),
            room_id: Uuid::new_v4().to_string(),
            user_id: Uuid::new_v4().to_string(),
            source: VoiceVideoStreamSource::ScreenShare,
        },
    )
    .expect("payload serializes");

    let json = serde_json::to_string(&envelope).expect("envelope serializes");
    assert!(json.contains("\"module\":\"voice_chat\""));
    assert!(json.contains("\"kind\":\"video_stream_ended\""));
    assert!(json.contains("\"source\":\"screen_share\""));
    let decoded: RealtimeEnvelope = serde_json::from_str(&json).expect("envelope decodes");

    assert_eq!(
        decoded.kind,
        RealtimeKind::VoiceChat(VoiceChatKind::VideoStreamEnded)
    );
    assert!(decoded.has_matching_module_kind());
}

#[test]
fn screen_end_preserves_audio_track_identity() {
    let track_id = Uuid::new_v4();
    let ended = VoiceVideoStreamEnded {
        session_id: Uuid::new_v4().to_string(),
        audio_track_id: Some(track_id),
        server_id: Uuid::new_v4().to_string(),
        room_id: Uuid::new_v4().to_string(),
        user_id: Uuid::new_v4().to_string(),
        source: VoiceVideoStreamSource::ScreenShare,
    };

    let decoded: VoiceVideoStreamEnded =
        serde_json::from_value(serde_json::to_value(&ended).unwrap()).unwrap();

    assert_eq!(decoded, ended);
}

#[test]
fn legacy_screen_end_does_not_identify_or_stop_audio() {
    let decoded: VoiceVideoStreamEnded = serde_json::from_value(serde_json::json!({
        "session_id": Uuid::new_v4().to_string(),
        "server_id": "server", "room_id": "room", "user_id": "user", "source": "screen_share"
    }))
    .unwrap();

    assert_eq!(decoded.audio_track_id, None);
    assert!(
        serde_json::to_value(decoded)
            .unwrap()
            .get("audio_track_id")
            .is_none()
    );
}

#[test]
fn microphone_uplink_grant_envelopes_round_trip() {
    let grant = Uuid::new_v4();
    let issued = RealtimeEnvelope::new(
        RealtimeModule::VoiceChat,
        RealtimeKind::VoiceChat(VoiceChatKind::MicrophoneUplinkGrantIssued),
        Some(Uuid::new_v4()),
        MicrophoneUplinkGrantIssued {
            grant: grant.to_string(),
            room_id: Uuid::new_v4().to_string(),
            expires_at: "2026-07-14T10:00:00Z".to_owned(),
        },
    )
    .expect("grant envelope serializes");
    let json = serde_json::to_string(&issued).expect("grant envelope encodes");
    let decoded: RealtimeEnvelope = serde_json::from_str(&json).expect("grant envelope decodes");

    assert_eq!(
        decoded.kind,
        RealtimeKind::VoiceChat(VoiceChatKind::MicrophoneUplinkGrantIssued)
    );
    assert!(decoded.has_matching_module_kind());

    let bind = RealtimeEnvelope::new(
        RealtimeModule::VoiceChat,
        RealtimeKind::VoiceChat(VoiceChatKind::BindMicrophoneUplink),
        Some(Uuid::new_v4()),
        BindMicrophoneUplink {
            grant: grant.to_string(),
        },
    )
    .expect("bind envelope serializes");
    assert!(bind.has_matching_module_kind());
}

#[test]
fn server_invites_envelope_round_trips() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Server,
        RealtimeKind::Server(ServerKind::ListServerInvites),
        Some(Uuid::new_v4()),
        ListServerInvites {
            server_id: Uuid::new_v4().to_string(),
        },
    )
    .expect("payload serializes");

    let json = serde_json::to_string(&envelope).expect("envelope serializes");
    assert!(json.contains("\"module\":\"server\""));
    assert!(json.contains("\"kind\":\"list_server_invites\""));
    let decoded: RealtimeEnvelope = serde_json::from_str(&json).expect("envelope decodes");

    assert_eq!(
        decoded.kind,
        RealtimeKind::Server(ServerKind::ListServerInvites)
    );
    assert!(decoded.has_matching_module_kind());
}

#[test]
fn social_presence_event_preserves_online_and_last_seen() {
    use crate::presence::UserPresence;

    let user_id = Uuid::new_v4().to_string();
    for (presence, expected) in [
        (
            UserPresence::Online,
            serde_json::json!({"status": "online"}),
        ),
        (
            UserPresence::Offline {
                last_seen_at: Some("2026-10-28T12:30:00Z".to_owned()),
            },
            serde_json::json!({"status": "offline", "last_seen_at": "2026-10-28T12:30:00Z"}),
        ),
        (
            UserPresence::Offline { last_seen_at: None },
            serde_json::json!({"status": "offline", "last_seen_at": null}),
        ),
    ] {
        let payload = PresenceChanged {
            user_id: user_id.clone(),
            presence: presence.clone(),
        };
        let envelope = RealtimeEnvelope::new(
            RealtimeModule::Social,
            RealtimeKind::Social(SocialKind::PresenceChanged),
            None,
            payload.clone(),
        )
        .expect("presence event serializes");
        assert!(envelope.has_matching_module_kind());
        assert_eq!(envelope.payload["presence"], expected);
        let decoded: PresenceChanged = serde_json::from_value(envelope.payload).unwrap();
        assert_eq!(decoded, payload);
    }
}

#[test]
fn social_changed_envelope_round_trips() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Social,
        RealtimeKind::Social(SocialKind::Changed),
        None,
        SocialChanged {
            reason: SocialChangeReason::DirectMessages,
            conversation_id: Some(Uuid::new_v4().to_string()),
        },
    )
    .expect("envelope serializes");

    let json = serde_json::to_string(&envelope).expect("envelope serializes");
    assert!(json.contains("\"module\":\"social\""));
    assert!(json.contains("\"kind\":\"changed\""));
    let decoded: RealtimeEnvelope = serde_json::from_str(&json).expect("envelope decodes");

    assert_eq!(decoded.kind, RealtimeKind::Social(SocialKind::Changed));
    assert!(decoded.has_matching_module_kind());
}

#[test]
fn direct_message_created_envelope_round_trips() {
    let message_id = Uuid::new_v4().to_string();
    let conversation_id = Uuid::new_v4().to_string();
    let sender_user_id = Uuid::new_v4().to_string();
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::Social,
        RealtimeKind::Social(SocialKind::DirectMessageCreated),
        None,
        DirectMessageCreated {
            message_id: message_id.clone(),
            conversation_id: conversation_id.clone(),
            message_seq: 42,
            sender_user_id: sender_user_id.clone(),
            sender_nickname: "alice".to_owned(),
            body: "Привет".to_owned(),
            created_at: "2026-07-13T00:00:00Z".to_owned(),
        },
    )
    .expect("envelope serializes");

    let json = serde_json::to_string(&envelope).expect("envelope serializes");
    let decoded: RealtimeEnvelope = serde_json::from_str(&json).expect("envelope decodes");
    let payload: DirectMessageCreated =
        serde_json::from_value(decoded.payload).expect("payload decodes");

    assert_eq!(
        decoded.kind,
        RealtimeKind::Social(SocialKind::DirectMessageCreated)
    );
    assert_eq!(payload.message_id, message_id);
    assert_eq!(payload.conversation_id, conversation_id);
    assert_eq!(payload.sender_user_id, sender_user_id);
    assert_eq!(payload.message_seq, 42);
}

#[test]
fn server_audio_bitrate_envelope_round_trips() {
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::VoiceChat,
        RealtimeKind::VoiceChat(VoiceChatKind::ServerAudioBitrateUpdated),
        None,
        ServerAudioBitrate {
            server_id: Uuid::new_v4().to_string(),
            audio_bitrate_bps: 48_000,
            quality_revision: None,
            limits: None,
        },
    )
    .expect("payload serializes");

    let json = serde_json::to_string(&envelope).expect("envelope serializes");
    assert!(json.contains("\"kind\":\"server_audio_bitrate_updated\""));
    assert!(json.contains("\"audio_bitrate_bps\":48000"));
    let decoded: RealtimeEnvelope = serde_json::from_str(&json).expect("envelope decodes");

    assert_eq!(
        decoded.kind,
        RealtimeKind::VoiceChat(VoiceChatKind::ServerAudioBitrateUpdated)
    );
    let payload: ServerAudioBitrate =
        serde_json::from_value(decoded.payload).expect("payload decodes");
    assert_eq!(payload.audio_bitrate_bps, 48_000);
}

#[test]
fn voice_network_quality_envelopes_round_trip() {
    let published = RealtimeEnvelope::new(
        RealtimeModule::VoiceChat,
        RealtimeKind::VoiceChat(VoiceChatKind::PublishNetworkQuality),
        None,
        PublishVoiceNetworkQuality { rtt_ms: 42 },
    )
    .expect("network quality publication serializes");
    let published_json =
        serde_json::to_string(&published).expect("network quality publication encodes");
    assert!(published_json.contains("\"kind\":\"publish_network_quality\""));
    assert!(published_json.contains("\"rtt_ms\":42"));

    let update = ParticipantNetworkQualityUpdated {
        session_id: Uuid::new_v4().to_string(),
        target_kind: VoiceNetworkTargetKind::DirectMessage,
        server_id: Uuid::new_v4().to_string(),
        room_id: Uuid::new_v4().to_string(),
        user_id: Uuid::new_v4().to_string(),
        rtt_ms: 73,
    };
    let envelope = RealtimeEnvelope::new(
        RealtimeModule::VoiceChat,
        RealtimeKind::VoiceChat(VoiceChatKind::ParticipantNetworkQualityUpdated),
        None,
        update.clone(),
    )
    .expect("network quality update serializes");
    let decoded: ParticipantNetworkQualityUpdated =
        serde_json::from_value(envelope.payload).expect("network quality update decodes");

    assert_eq!(decoded, update);
}

#[test]
fn voice_room_snapshot_with_audio_bitrate_round_trips() {
    #[derive(serde::Deserialize)]
    struct LegacyVoiceRoomSnapshot {
        server_id: String,
        room_id: String,
        participants: Vec<VoiceRoomParticipant>,
    }

    let snapshot = VoiceRoomSnapshot {
        self_session_id: None,
        server_id: Uuid::new_v4().to_string(),
        room_id: Uuid::new_v4().to_string(),
        participants: vec![VoiceRoomParticipant {
            microphone_enabled: true,
            output_muted: false,
            session_id: Uuid::new_v4().to_string(),
            voice_protocol_version: 4,
            device_kind: VoiceDeviceKind::Desktop,
            user_id: Uuid::new_v4().to_string(),
            nickname: "voice_user".to_owned(),
            avatar_url: None,
            joined_at: "2026-09-01T00:00:00Z".to_owned(),
        }],
        audio_bitrate_bps: Some(48_000),
        quality_revision: None,
        limits: None,
    };

    let json = serde_json::to_string(&snapshot).expect("snapshot serializes");
    let decoded: VoiceRoomSnapshot = serde_json::from_str(&json).expect("snapshot deserializes");
    let legacy: LegacyVoiceRoomSnapshot =
        serde_json::from_str(&json).expect("legacy client ignores additive field");

    assert_eq!(decoded, snapshot);
    assert_eq!(decoded.audio_bitrate_bps, Some(48_000));
    assert_eq!(legacy.server_id, snapshot.server_id);
    assert_eq!(legacy.room_id, snapshot.room_id);
    assert_eq!(legacy.participants, snapshot.participants);
}

#[test]
fn voice_room_snapshot_accepts_legacy_payload_without_audio_bitrate() {
    let server_id = Uuid::new_v4().to_string();
    let room_id = Uuid::new_v4().to_string();
    let json = serde_json::json!({
        "server_id": server_id,
        "room_id": room_id,
        "participants": [],
    });

    let decoded: VoiceRoomSnapshot = serde_json::from_value(json).expect("legacy snapshot decodes");

    assert_eq!(decoded.server_id, server_id);
    assert_eq!(decoded.room_id, room_id);
    assert_eq!(decoded.audio_bitrate_bps, None);
}

#[test]
fn avatar_fields_round_trip_in_realtime_payloads() {
    let message = TextChatMessage {
        reply: None,
        id: Uuid::new_v4().to_string(),
        server_id: Uuid::new_v4().to_string(),
        room_id: Uuid::new_v4().to_string(),
        author_user_id: Uuid::new_v4().to_string(),
        author_nickname: "avatar_user".to_owned(),
        author_avatar_url: Some("http://localhost/api/images/avatar".to_owned()),
        body: "hello".to_owned(),
        attachments: Vec::new(),
        delivery_status: None,
        created_at: "2026-05-13T00:00:00Z".to_owned(),
        edited_at: None,
    };
    let decoded: TextChatMessage =
        serde_json::from_str(&serde_json::to_string(&message).expect("message serializes"))
            .expect("message decodes");
    assert_eq!(decoded.author_avatar_url, message.author_avatar_url);

    let participant = VoiceRoomParticipant {
        microphone_enabled: true,
        output_muted: false,
        session_id: Uuid::new_v4().to_string(),
        voice_protocol_version: 4,
        device_kind: VoiceDeviceKind::Desktop,
        user_id: Uuid::new_v4().to_string(),
        nickname: "voice_user".to_owned(),
        avatar_url: Some("http://localhost/api/images/avatar".to_owned()),
        joined_at: "2026-05-13T00:00:00Z".to_owned(),
    };
    let decoded: VoiceRoomParticipant =
        serde_json::from_str(&serde_json::to_string(&participant).expect("participant serializes"))
            .expect("participant decodes");
    assert_eq!(decoded.avatar_url, participant.avatar_url);
}

#[test]
fn message_serialization_does_not_embed_author_role_metadata() {
    let legacy = serde_json::json!({
        "id": "message", "server_id": "server", "room_id": "room",
        "author_user_id": "user", "author_nickname": "Автор",
        "author_avatar_url": null, "body": "Привет", "attachments": [],
        "created_at": "2026-10-26T00:00:00Z",
        "author_role_color": "#22c55e"
    });
    let message: TextChatMessage = serde_json::from_value(legacy).unwrap();
    let encoded = serde_json::to_value(message).unwrap();

    assert_eq!(encoded["author_user_id"], "user");
    assert!(encoded.get("author_role_color").is_none());
    assert!(encoded.get("role_ids").is_none());
}

#[test]
fn message_edited_kind_and_optional_edit_timestamp_preserve_wire_compatibility() {
    let kind = RealtimeKind::TextChat(TextChatKind::MessageEdited);
    assert_eq!(serde_json::to_value(kind).unwrap(), "message_edited");

    let legacy = serde_json::json!({
        "id": "message-id",
        "server_id": "server-id",
        "room_id": "room-id",
        "author_user_id": "user-id",
        "author_nickname": "Автор",
        "body": "Исходный текст",
        "created_at": "2026-10-23T00:00:00Z"
    });
    let message: TextChatMessage = serde_json::from_value(legacy).expect("legacy message decodes");
    assert_eq!(message.edited_at, None);
}

#[test]
fn room_reply_fields_are_backward_compatible() {
    let legacy = serde_json::json!({"server_id":"server", "room_id":"room", "body":"text"});
    let mut request: SendMessage = serde_json::from_value(legacy).unwrap();
    assert!(request.reply_to_message_id.is_none());
    assert!(
        serde_json::to_value(&request)
            .unwrap()
            .get("reply_to_message_id")
            .is_none()
    );
    request.reply_to_message_id = Some("original".to_owned());
    assert_eq!(
        serde_json::from_value::<SendMessage>(serde_json::to_value(&request).unwrap()).unwrap(),
        request
    );
    let legacy = serde_json::json!({"id":"message", "server_id":"server", "room_id":"room", "author_user_id":"user", "author_nickname":"author", "author_avatar_url":null, "body":"text", "created_at":"2026-11-29T00:00:00Z"});
    let mut message: TextChatMessage = serde_json::from_value(legacy).unwrap();
    assert!(message.reply.is_none());
    assert!(
        serde_json::to_value(&message)
            .unwrap()
            .get("reply")
            .is_none()
    );
    for (author_nickname, body) in [
        (Some("author".to_owned()), Some("original body".to_owned())),
        (None, None),
    ] {
        message.reply = Some(TextChatReply {
            message_id: "original".to_owned(),
            author_nickname,
            body,
            edited_at: None,
            unavailable: false,
        });
        assert_eq!(
            serde_json::from_value::<TextChatMessage>(serde_json::to_value(&message).unwrap())
                .unwrap(),
            message
        );
    }
}
