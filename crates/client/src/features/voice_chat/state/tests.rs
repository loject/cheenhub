//! Проверки перехода состояний голосового подключения по снимкам участников.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use cheenhub_contracts::realtime::{VoiceRoomParticipant, VoiceRoomSnapshot};
use cheenhub_contracts::rest::AuthUser;
use dioxus::prelude::*;

use crate::features::audio_playback::AudioPlaybackHandle;
use crate::features::camera::CameraHandle;
use crate::features::limits::DEFAULT_VOICE_AUDIO_BITRATE_BPS;
use crate::features::microphone::MicrophoneHandle;
use crate::features::realtime::{RealtimeError, create_handle};
use crate::features::screen_share::ScreenShareHandle;
use cheenhub_contracts::ServerLimits;

use super::actions::JoinedVoiceRoom;
use super::{VoiceConnectionHandle, VoiceConnectionParts, VoiceConnectionState, VoiceRoomTarget};

mod media_encoding;
mod regressions;

const CURRENT_USER_ID: &str = "current-user";
const PEER_USER_ID: &str = "peer-user";

fn current_user() -> AuthUser {
    AuthUser {
        id: CURRENT_USER_ID.to_owned(),
        nickname: "Текущий".to_owned(),
        email: "current@example.com".to_owned(),
        registered_at: "2026-01-01T00:00:00Z".to_owned(),
        has_password: false,
        avatar_url: None,
    }
}

fn participant(user_id: &str) -> VoiceRoomParticipant {
    VoiceRoomParticipant {
        microphone_enabled: true,
        output_muted: false,
        session_id: uuid::Uuid::new_v4().to_string(),
        voice_protocol_version: 5,
        device_kind: cheenhub_contracts::realtime::VoiceDeviceKind::Desktop,
        user_id: user_id.to_owned(),
        nickname: user_id.to_owned(),
        avatar_url: None,
        joined_at: "2026-01-01T00:00:00Z".to_owned(),
    }
}

fn snapshot(
    target: &VoiceRoomTarget,
    participants: Vec<VoiceRoomParticipant>,
) -> VoiceRoomSnapshot {
    VoiceRoomSnapshot {
        server_id: target.server_id.clone(),
        room_id: target.room_id.clone(),
        participants,
        self_session_id: None,
        audio_bitrate_bps: None,
        quality_revision: None,
        limits: None,
    }
}

/// Поколение join-операции, считающееся текущей в тестовых handle.
const ACTIVE_JOIN_GENERATION: u64 = 1;

fn voice_handle(
    state: VoiceConnectionState,
) -> (
    VoiceConnectionHandle,
    MicrophoneHandle,
    CameraHandle,
    ScreenShareHandle,
) {
    voice_handle_with_generation(state, Rc::new(Cell::new(ACTIVE_JOIN_GENERATION)))
}

fn voice_handle_with_generation(
    state: VoiceConnectionState,
    join_generation: Rc<Cell<u64>>,
) -> (
    VoiceConnectionHandle,
    MicrophoneHandle,
    CameraHandle,
    ScreenShareHandle,
) {
    let microphone = MicrophoneHandle::for_test();
    let camera = CameraHandle::for_test();
    let screen_share = ScreenShareHandle::for_test();
    let handle = VoiceConnectionHandle::new(VoiceConnectionParts {
        camera: camera.clone(),
        screen_share: screen_share.clone(),
        state: Signal::new(state),
        kicked_from_room: Signal::new(None),
        join_confirmation: Signal::new(None),
        eviction_notice: Signal::new(None),
        pending_eviction: Rc::new(RefCell::new(None)),
        disconnected_presence: Rc::new(RefCell::new(None)),
        speaking_users: Signal::new(Vec::new()),
        room_snapshots: Signal::new(Vec::new()),
        remembered_room: Signal::new(None),
        media_session: Signal::new(None),
        speaking_generations: Rc::new(RefCell::new(HashMap::new())),
        join_generation,
        realtime_bitrate: Default::default(),
        quality_revision: Default::default(),
        realtime_video_limits: Default::default(),
        realtime: create_handle(),
        microphone: microphone.clone(),
        playback: AudioPlaybackHandle::for_test(),
        current_user: current_user(),
    });
    (handle, microphone, camera, screen_share)
}

fn connected_participant_ids(state: &VoiceConnectionState) -> Option<Vec<String>> {
    match state {
        VoiceConnectionState::Connected { participants, .. } => Some(
            participants
                .iter()
                .map(|participant| participant.user_id.clone())
                .collect(),
        ),
        _ => None,
    }
}

fn with_dioxus_runtime<T>(body: impl FnOnce() -> T) -> T {
    let vdom = VirtualDom::new(|| rsx! {});
    vdom.in_scope(ScopeId::ROOT, body)
}

#[test]
fn participants_changed_from_another_device_cannot_confirm_in_flight_join() {
    with_dioxus_runtime(|| {
        let target =
            VoiceRoomTarget::direct_message("conversation-1".to_owned(), "Лиса".to_owned());
        let (handle, _microphone, ..) = voice_handle(VoiceConnectionState::Connecting {
            target: target.clone(),
        });

        handle.apply_snapshot(snapshot(
            &target,
            vec![participant(CURRENT_USER_ID), participant(PEER_USER_ID)],
        ));

        assert!(matches!(
            handle.state(),
            VoiceConnectionState::Connecting { .. }
        ));
    });
}

#[test]
fn late_join_response_does_not_overwrite_fresher_participants_changed() {
    with_dioxus_runtime(|| {
        let target =
            VoiceRoomTarget::direct_message("conversation-1".to_owned(), "Лиса".to_owned());
        let (handle, _microphone, ..) = voice_handle(VoiceConnectionState::Connecting {
            target: target.clone(),
        });
        let self_session_id = uuid::Uuid::new_v4().to_string();
        let mut self_participant = participant(CURRENT_USER_ID);
        self_participant.session_id = self_session_id.clone();
        handle.apply_snapshot(snapshot(
            &target,
            vec![self_participant, participant(PEER_USER_ID)],
        ));
        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![participant(CURRENT_USER_ID)]),
                self_session_id,
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        let participants = connected_participant_ids(&handle.state())
            .expect("state should stay connected after the stale join response");
        assert_eq!(
            participants,
            vec![CURRENT_USER_ID.to_owned(), PEER_USER_ID.to_owned()]
        );
    });
}

#[test]
fn late_join_response_applies_server_bitrate_without_touching_participants() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connecting {
                target: target.clone(),
            });
        let self_session_id = uuid::Uuid::new_v4().to_string();
        let mut self_participant = participant(CURRENT_USER_ID);
        self_participant.session_id = self_session_id.clone();
        handle.apply_snapshot(snapshot(
            &target,
            vec![self_participant, participant(PEER_USER_ID)],
        ));
        assert!(matches!(
            handle.state(),
            VoiceConnectionState::Connecting { .. }
        ));

        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![participant(CURRENT_USER_ID)]),
                self_session_id,
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        let participants = connected_participant_ids(&handle.state())
            .expect("state should stay connected after the late join response");
        assert_eq!(
            participants,
            vec![CURRENT_USER_ID.to_owned(), PEER_USER_ID.to_owned()]
        );
        assert_eq!(microphone.target_bitrate_bps_for_test(), 48_000);
    });
}

#[test]
fn successful_join_response_completes_connecting_state() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connecting {
                target: target.clone(),
            });

        let self_session_id = uuid::Uuid::new_v4().to_string();
        let mut own = participant(CURRENT_USER_ID);
        own.session_id = self_session_id.clone();
        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![own]),
                self_session_id,
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        let participants = connected_participant_ids(&handle.state())
            .expect("successful join response should complete the in-flight join");
        assert_eq!(participants, vec![CURRENT_USER_ID.to_owned()]);
        assert_eq!(microphone.target_bitrate_bps_for_test(), 48_000);
    });
}

#[test]
fn join_response_for_other_target_is_fully_ignored() {
    with_dioxus_runtime(|| {
        let current_target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-2".to_owned(),
            "Другая".to_owned(),
        );
        let stale_target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connecting {
                target: current_target.clone(),
            });

        handle.complete_join(
            &stale_target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&stale_target, vec![participant(CURRENT_USER_ID)]),
                self_session_id: uuid::Uuid::new_v4().to_string(),
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        assert!(matches!(
            handle.state(),
            VoiceConnectionState::Connecting { .. }
        ));
        assert_eq!(
            microphone.target_bitrate_bps_for_test(),
            DEFAULT_VOICE_AUDIO_BITRATE_BPS
        );
    });
}

#[test]
fn stale_join_generation_is_fully_ignored_even_for_same_room() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        // Текущей операцией считается rejoin той же комнаты (поколение 2);
        // ответ приходит от предыдущего join (поколение 1).
        let (handle, microphone, ..) = voice_handle_with_generation(
            VoiceConnectionState::Connected {
                target: target.clone(),
                participants: vec![participant(CURRENT_USER_ID), participant(PEER_USER_ID)],
            },
            Rc::new(Cell::new(2)),
        );
        microphone.set_bitrate_bps(128_000);

        handle.complete_join(
            &target,
            1,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![participant(CURRENT_USER_ID)]),
                self_session_id: uuid::Uuid::new_v4().to_string(),
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        let participants = connected_participant_ids(&handle.state())
            .expect("state should stay connected after the stale generation response");
        assert_eq!(
            participants,
            vec![CURRENT_USER_ID.to_owned(), PEER_USER_ID.to_owned()]
        );
        assert_eq!(microphone.target_bitrate_bps_for_test(), 128_000);
    });
}

#[test]
fn current_join_generation_applies_bitrate_to_connected_room() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connected {
                target: target.clone(),
                participants: vec![participant(CURRENT_USER_ID), participant(PEER_USER_ID)],
            });

        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![participant(CURRENT_USER_ID)]),
                self_session_id: uuid::Uuid::new_v4().to_string(),
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        let participants = connected_participant_ids(&handle.state())
            .expect("state should stay connected after the current generation response");
        assert_eq!(
            participants,
            vec![CURRENT_USER_ID.to_owned(), PEER_USER_ID.to_owned()]
        );
        assert_eq!(microphone.target_bitrate_bps_for_test(), 48_000);
    });
}

#[test]
fn connecting_join_response_prefers_realtime_bitrate_over_stale_value() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, camera, screen_share) =
            voice_handle(VoiceConnectionState::Connecting {
                target: target.clone(),
            });

        // Realtime-событие приходит до ответа join: значение записано и уже
        // применено к микрофону.
        microphone.set_bitrate_bps(64_000);
        handle.record_realtime_bitrate("server-1", 64_000);
        let fresh_limits = cheenhub_contracts::ServerLimits {
            audio_bitrate_max_bps: 64_000,
            camera_bitrate_max_bps: 2_000_000,
            screen_share_bitrate_max_bps: 4_000_000,
        };
        handle.apply_realtime_video_limits("server-1", fresh_limits);

        let self_session_id = uuid::Uuid::new_v4().to_string();
        let mut own = participant(CURRENT_USER_ID);
        own.session_id = self_session_id.clone();
        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![own]),
                self_session_id,
                audio_bitrate_bps: 48_000,
                limits: Some(cheenhub_contracts::ServerLimits {
                    audio_bitrate_max_bps: 48_000,
                    camera_bitrate_max_bps: 1_200_000,
                    screen_share_bitrate_max_bps: 2_500_000,
                }),
            },
        );

        // Ответ join устарел и не должен перезаписывать свежее realtime-значение.
        assert_eq!(microphone.target_bitrate_bps_for_test(), 64_000);
        assert_eq!(camera.limits(), Some(fresh_limits));
        assert_eq!(screen_share.limits(), Some(fresh_limits));
    });
}

#[test]
fn connected_join_response_prefers_realtime_bitrate_over_stale_value() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connected {
                target: target.clone(),
                participants: vec![participant(CURRENT_USER_ID), participant(PEER_USER_ID)],
            });

        // Realtime-событие применено в уже подключённой комнате для этого сервера.
        microphone.set_bitrate_bps(64_000);
        handle.record_realtime_bitrate("server-1", 64_000);

        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![participant(CURRENT_USER_ID)]),
                self_session_id: uuid::Uuid::new_v4().to_string(),
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        assert_eq!(microphone.target_bitrate_bps_for_test(), 64_000);
    });
}

#[test]
fn realtime_bitrate_recording_is_reset_on_new_join_generation() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connecting {
                target: target.clone(),
            });

        microphone.set_bitrate_bps(64_000);
        handle.record_realtime_bitrate("server-1", 64_000);

        // Новая join-операция инвалидирует накопленное значение.
        let generation = handle.next_join_generation();

        let self_session_id = uuid::Uuid::new_v4().to_string();
        let mut own = participant(CURRENT_USER_ID);
        own.session_id = self_session_id.clone();
        handle.complete_join(
            &target,
            generation,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![own]),
                self_session_id,
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        // Ответ join с новой генерацией применяется как источник правды.
        assert_eq!(microphone.target_bitrate_bps_for_test(), 48_000);
    });
}

#[test]
fn stale_join_generation_failure_is_ignored_for_same_room() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        // Текущей операцией считается rejoin той же комнаты (поколение 2).
        let (handle, _microphone, ..) = voice_handle_with_generation(
            VoiceConnectionState::Connecting {
                target: target.clone(),
            },
            Rc::new(Cell::new(2)),
        );

        handle.apply_join_failure(&target, 1, RealtimeError::new("старая ошибка входа"));

        assert!(matches!(
            handle.state(),
            VoiceConnectionState::Connecting { .. }
        ));
    });
}

#[test]
fn device_conflict_is_exposed_for_confirmation() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server("server".into(), "room".into(), "Общая".into());
        let (handle, ..) = voice_handle(VoiceConnectionState::Connecting {
            target: target.clone(),
        });
        handle.apply_join_failure(
            &target,
            ACTIVE_JOIN_GENERATION,
            RealtimeError::rejected(
                cheenhub_contracts::realtime::RejectionCode::VoiceDeviceConfirmationRequired,
                "Требуется подтверждение",
            ),
        );

        let confirmation = (handle.join_confirmation)().expect("ожидается окно подтверждения");
        assert_eq!(confirmation.target, target);
        assert!(!confirmation.same_auth_session);
    });
}

#[test]
fn eviction_affects_only_the_authenticated_voice_session() {
    use cheenhub_contracts::realtime::{
        VoiceNetworkTargetKind, VoicePresenceEvicted, VoicePresenceEvictionReason,
    };
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server("server".into(), "room".into(), "Общая".into());
        let own_session_id = uuid::Uuid::new_v4();
        let mut own = participant(CURRENT_USER_ID);
        own.session_id = own_session_id.to_string();
        let (handle, ..) = voice_handle(VoiceConnectionState::Connected {
            target: target.clone(),
            participants: vec![own],
        });
        let mut media_session = handle.media_session;
        media_session.set(Some(super::VoiceMediaSession {
            target: target.clone(),
            session_id: own_session_id,
        }));
        let mut event = VoicePresenceEvicted {
            session_id: uuid::Uuid::new_v4().to_string(),
            joined_at: "2026-01-01T00:00:00Z".to_owned(),
            target_kind: VoiceNetworkTargetKind::Server,
            server_id: target.server_id.clone(),
            room_id: target.room_id.clone(),
            reason: VoicePresenceEvictionReason::SameAuthSessionTakeover,
        };
        handle.apply_eviction(event.clone());
        assert!(matches!(
            handle.state(),
            VoiceConnectionState::Connected { .. }
        ));
        assert_eq!((handle.eviction_notice)(), None);

        event.session_id = own_session_id.to_string();
        handle.apply_eviction(event);
        assert!(matches!(handle.state(), VoiceConnectionState::Disconnected));
        assert_eq!((handle.media_session)(), None);
        assert_eq!(
            (handle.eviction_notice)(),
            Some(VoicePresenceEvictionReason::SameAuthSessionTakeover)
        );
    });
}

#[test]
fn eviction_received_during_join_cancels_matching_join_confirmation() {
    use cheenhub_contracts::realtime::{
        VoiceNetworkTargetKind, VoicePresenceEvicted, VoicePresenceEvictionReason,
    };
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server("server".into(), "room".into(), "Общая".into());
        let (handle, ..) = voice_handle(VoiceConnectionState::Connecting {
            target: target.clone(),
        });
        let session_id = uuid::Uuid::new_v4().to_string();
        handle.apply_eviction(VoicePresenceEvicted {
            session_id: session_id.clone(),
            joined_at: "2026-01-01T00:00:00Z".to_owned(),
            target_kind: VoiceNetworkTargetKind::Server,
            server_id: target.server_id.clone(),
            room_id: target.room_id.clone(),
            reason: VoicePresenceEvictionReason::AnotherDeviceTransition,
        });
        let mut own = participant(CURRENT_USER_ID);
        own.session_id = session_id.clone();
        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![own]),
                self_session_id: session_id,
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );
        assert!(matches!(handle.state(), VoiceConnectionState::Disconnected));
        assert_eq!((handle.media_session)(), None);
        assert_eq!(
            (handle.eviction_notice)(),
            Some(VoicePresenceEvictionReason::AnotherDeviceTransition)
        );
    });
}

#[test]
fn snapshot_without_own_session_does_not_keep_same_user_connected() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server("server".into(), "room".into(), "Общая".into());
        let (handle, ..) = voice_handle(VoiceConnectionState::Connected {
            target: target.clone(),
            participants: vec![participant(CURRENT_USER_ID)],
        });
        let mut media_session = handle.media_session;
        media_session.set(Some(super::VoiceMediaSession {
            target: target.clone(),
            session_id: uuid::Uuid::new_v4(),
        }));
        handle.apply_snapshot(snapshot(&target, vec![participant(CURRENT_USER_ID)]));
        assert!(matches!(handle.state(), VoiceConnectionState::Disconnected));
    });
}

#[test]
fn current_join_generation_failure_sets_error() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, _microphone, ..) = voice_handle(VoiceConnectionState::Connecting {
            target: target.clone(),
        });

        handle.apply_join_failure(
            &target,
            ACTIVE_JOIN_GENERATION,
            RealtimeError::new("ошибка входа"),
        );

        assert!(matches!(handle.state(), VoiceConnectionState::Error { .. }));
    });
}

#[test]
fn stale_join_generation_timeout_is_ignored_for_same_room() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        // Текущей операцией считается rejoin той же комнаты (поколение 2).
        let (handle, _microphone, ..) = voice_handle_with_generation(
            VoiceConnectionState::Connecting {
                target: target.clone(),
            },
            Rc::new(Cell::new(2)),
        );

        handle.apply_join_timeout(&target, 1);

        assert!(matches!(
            handle.state(),
            VoiceConnectionState::Connecting { .. }
        ));
    });
}

#[test]
fn current_join_generation_timeout_sets_error() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, _microphone, ..) = voice_handle(VoiceConnectionState::Connecting {
            target: target.clone(),
        });

        handle.apply_join_timeout(&target, ACTIVE_JOIN_GENERATION);

        assert!(matches!(handle.state(), VoiceConnectionState::Error { .. }));
    });
}

#[test]
fn participants_changed_without_current_user_keeps_connecting() {
    with_dioxus_runtime(|| {
        let target =
            VoiceRoomTarget::direct_message("conversation-1".to_owned(), "Лиса".to_owned());
        let (handle, _microphone, ..) = voice_handle(VoiceConnectionState::Connecting {
            target: target.clone(),
        });

        handle.apply_snapshot(snapshot(&target, vec![participant(PEER_USER_ID)]));

        assert!(matches!(
            handle.state(),
            VoiceConnectionState::Connecting { .. }
        ));
    });
}

#[test]
fn connected_server_room_updates_participants_from_snapshot() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, _microphone, ..) = voice_handle(VoiceConnectionState::Connected {
            target: target.clone(),
            participants: vec![participant(CURRENT_USER_ID)],
        });

        handle.apply_snapshot(snapshot(
            &target,
            vec![participant(CURRENT_USER_ID), participant(PEER_USER_ID)],
        ));

        let participants = connected_participant_ids(&handle.state())
            .expect("connected server room should stay connected");
        assert_eq!(
            participants,
            vec![CURRENT_USER_ID.to_owned(), PEER_USER_ID.to_owned()]
        );
    });
}

#[test]
fn connected_server_room_without_current_user_marks_kick() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, _microphone, ..) = voice_handle(VoiceConnectionState::Connected {
            target: target.clone(),
            participants: vec![participant(CURRENT_USER_ID), participant(PEER_USER_ID)],
        });

        handle.apply_snapshot(snapshot(&target, vec![participant(PEER_USER_ID)]));

        assert!(matches!(handle.state(), VoiceConnectionState::Disconnected));
        assert_eq!((handle.kicked_from_room)(), Some("Общий".to_owned()));
    });
}

#[test]
fn manual_leave_clears_recovery_target_while_disconnected() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server("server-1".into(), "room-1".into(), "Общая".into());
        let (mut handle, ..) = voice_handle(VoiceConnectionState::Disconnected);
        handle.remember_room(target);

        handle.leave();

        assert_eq!(handle.take_remembered_room(), None);
    });
}

#[test]
fn connected_target_identifies_server_and_direct_message_calls() {
    let server = VoiceRoomTarget::server("server-1".into(), "room-1".into(), "Общая".into());
    let direct_message = VoiceRoomTarget::direct_message("dm-1".into(), "Друг".into());

    for target in [server, direct_message] {
        let state = VoiceConnectionState::Connected {
            target: target.clone(),
            participants: vec![],
        };

        assert_eq!(state.connected_target(), Some(target));
    }
}

#[test]
fn connected_target_ignores_unconfirmed_and_ended_calls() {
    let target = VoiceRoomTarget::server("server-1".into(), "room-1".into(), "Общая".into());
    let states = [
        VoiceConnectionState::Disconnected,
        VoiceConnectionState::Connecting {
            target: target.clone(),
        },
        VoiceConnectionState::Disconnecting {
            target: target.clone(),
            participants: vec![],
        },
        VoiceConnectionState::Error {
            target: Some(target),
            message: "Не удалось подключиться".into(),
        },
    ];

    for state in states {
        assert_eq!(state.connected_target(), None);
    }
}

#[test]
fn join_applies_limits_from_response() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connecting {
                target: target.clone(),
            });
        let limits = ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        };
        let self_session_id = uuid::Uuid::new_v4().to_string();
        let mut own = participant(CURRENT_USER_ID);
        own.session_id = self_session_id.clone();

        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![own]),
                self_session_id,
                audio_bitrate_bps: 48_000,
                limits: Some(limits),
            },
        );

        assert_eq!(handle.camera.limits(), Some(limits));
        assert_eq!(handle.screen_share.limits(), Some(limits));
        assert_eq!(microphone.target_bitrate_bps_for_test(), 48_000);
    });
}

#[test]
fn late_join_response_applies_limits() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, _microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connected {
                target: target.clone(),
                participants: vec![participant(CURRENT_USER_ID)],
            });
        let limits = ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        };

        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![participant(CURRENT_USER_ID)]),
                self_session_id: uuid::Uuid::new_v4().to_string(),
                audio_bitrate_bps: 48_000,
                limits: Some(limits),
            },
        );

        assert_eq!(handle.camera.limits(), Some(limits));
        assert_eq!(handle.screen_share.limits(), Some(limits));
    });
}

#[test]
fn dm_join_resets_stale_server_video_limits() {
    with_dioxus_runtime(|| {
        let target =
            VoiceRoomTarget::direct_message("conversation-1".to_owned(), "Лиса".to_owned());
        let (handle, microphone, _camera, _screen_share) =
            voice_handle(VoiceConnectionState::Connecting {
                target: target.clone(),
            });
        // Предшествующее серверное соединение оставило лимиты уровня.
        let stale = ServerLimits {
            audio_bitrate_max_bps: 48_000,
            camera_bitrate_max_bps: 1_200_000,
            screen_share_bitrate_max_bps: 2_500_000,
        };
        handle.camera.set_limits(Some(stale));
        handle.screen_share.set_limits(Some(stale));
        assert!(handle.camera.limits().is_some());
        let self_session_id = uuid::Uuid::new_v4().to_string();
        let mut own = participant(CURRENT_USER_ID);
        own.session_id = self_session_id.clone();

        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: snapshot(&target, vec![own]),
                self_session_id,
                audio_bitrate_bps: DEFAULT_VOICE_AUDIO_BITRATE_BPS,
                limits: None,
            },
        );

        // DM не несёт серверные лимиты: они сбрасываются к локальным дефолтам.
        assert_eq!(handle.camera.limits(), None);
        assert_eq!(handle.screen_share.limits(), None);
        assert_eq!(
            microphone.target_bitrate_bps_for_test(),
            DEFAULT_VOICE_AUDIO_BITRATE_BPS
        );
    });
}

#[test]
fn newer_join_snapshot_rejects_delayed_quality_publication() {
    with_dioxus_runtime(|| {
        let target = VoiceRoomTarget::server(
            "server-1".to_owned(),
            "room-1".to_owned(),
            "Общий".to_owned(),
        );
        let (handle, microphone, ..) = voice_handle(VoiceConnectionState::Connecting {
            target: target.clone(),
        });
        assert!(handle.accept_quality_revision(Some(3)));
        handle.record_realtime_bitrate("server-1", 24_000);
        let mut own = participant(CURRENT_USER_ID);
        let self_session_id = uuid::Uuid::new_v4().to_string();
        own.session_id = self_session_id.clone();
        let mut joined_snapshot = snapshot(&target, vec![own]);
        joined_snapshot.quality_revision = Some(5);

        handle.complete_join(
            &target,
            ACTIVE_JOIN_GENERATION,
            JoinedVoiceRoom {
                snapshot: joined_snapshot,
                self_session_id,
                audio_bitrate_bps: 48_000,
                limits: None,
            },
        );

        assert_eq!(microphone.target_bitrate_bps_for_test(), 48_000);
        assert!(!handle.accept_quality_revision(Some(4)));
        assert!(handle.accept_quality_revision(Some(6)));
    });
}
