//! Проверки подсчёта активных видеоисточников голосового чата.

use cheenhub_contracts::media::MediaDatagramKind;
use uuid::Uuid;

use super::super::{VideoAdmission, VideoDropReason, VideoPublicationTracker};
use super::support::{
    key_frame_datagram, level_0_camera_limit, level_0_screen_limit, presence, screen_datagram,
    sized_key_frame,
};
use std::time::{Duration, Instant};

#[test]
fn camera_and_screen_of_one_session_count_as_two_sources() {
    let mut tracker = VideoPublicationTracker::default();
    let session_id = Uuid::new_v4();
    let room_id = Uuid::new_v4();
    let now = Instant::now();
    let camera = key_frame_datagram(MediaDatagramKind::CameraFrame, room_id);
    let screen = screen_datagram(room_id);

    assert_eq!(
        tracker.inspect_at(session_id, &camera, level_0_camera_limit(), now),
        VideoAdmission::Forward
    );
    assert_eq!(
        tracker.inspect_at(session_id, &screen, level_0_screen_limit(), now),
        VideoAdmission::Forward
    );
    assert_eq!(tracker.active_source_count(now), 2);
}

#[test]
fn two_sessions_of_one_user_are_not_merged() {
    let mut tracker = VideoPublicationTracker::default();
    let room_id = Uuid::new_v4();
    let now = Instant::now();
    let camera = key_frame_datagram(MediaDatagramKind::CameraFrame, room_id);
    let screen = screen_datagram(room_id);

    for session_id in [Uuid::new_v4(), Uuid::new_v4()] {
        assert_eq!(
            tracker.inspect_at(session_id, &camera, level_0_camera_limit(), now),
            VideoAdmission::Forward
        );
        assert_eq!(
            tracker.inspect_at(session_id, &screen, level_0_screen_limit(), now),
            VideoAdmission::Forward
        );
    }

    assert_eq!(tracker.active_source_count(now), 4);
}

#[test]
fn repeated_packets_do_not_add_sources_or_extend_activity() {
    let mut tracker = VideoPublicationTracker::default();
    let session_id = Uuid::new_v4();
    let room_id = Uuid::new_v4();
    let started = Instant::now();
    let camera = key_frame_datagram(MediaDatagramKind::CameraFrame, room_id);

    assert_eq!(
        tracker.inspect_at(session_id, &camera, level_0_camera_limit(), started),
        VideoAdmission::Forward
    );
    // Повторы не пересылаются и не продлевают активность источника.
    for repeat in 1..=5u64 {
        let moment = started + Duration::from_secs(repeat * 5);
        assert_eq!(
            tracker.inspect_at(session_id, &camera, level_0_camera_limit(), moment),
            VideoAdmission::Drop(VideoDropReason::DuplicateFrame)
        );
        assert_eq!(tracker.publications.len(), 1);
        let expected = u32::from(repeat < 2);
        assert_eq!(
            tracker.active_source_count(moment) as u32,
            expected,
            "повтор пакета с той же последовательностью не продлевает активность"
        );
    }
}

#[test]
fn source_expires_after_ten_seconds_without_frames() {
    let mut tracker = VideoPublicationTracker::default();
    let session_id = Uuid::new_v4();
    let room_id = Uuid::new_v4();
    let started = Instant::now();
    let camera = key_frame_datagram(MediaDatagramKind::CameraFrame, room_id);

    assert_eq!(
        tracker.inspect_at(session_id, &camera, level_0_camera_limit(), started),
        VideoAdmission::Forward
    );

    assert_eq!(
        tracker.active_source_count(started + Duration::from_secs(9)),
        1
    );
    assert_eq!(
        tracker.active_source_count(started + Duration::from_secs(10)),
        0
    );
}

#[test]
fn rejected_video_never_becomes_active() {
    let mut tracker = VideoPublicationTracker::default();
    let session_id = Uuid::new_v4();
    let room_id = Uuid::new_v4();
    let started = Instant::now();
    let mut oversized = sized_key_frame(MediaDatagramKind::CameraFrame, room_id, 1920, 1080);
    oversized.payload.resize(350_001, 0);
    let mut awaiting_key_frame = key_frame_datagram(MediaDatagramKind::CameraFrame, room_id);
    awaiting_key_frame.sequence = 2;
    awaiting_key_frame.flags = 0;
    awaiting_key_frame.payload.clear();

    assert!(matches!(
        tracker.inspect_at(session_id, &oversized, level_0_camera_limit(), started),
        VideoAdmission::Drop(VideoDropReason::BitrateLimitExceeded { .. })
    ));
    assert_eq!(
        tracker.inspect_at(
            session_id,
            &awaiting_key_frame,
            level_0_camera_limit(),
            started
        ),
        VideoAdmission::Drop(VideoDropReason::AwaitingKeyFrame)
    );
    assert_eq!(tracker.active_source_count(started), 0);
}

#[test]
fn stopping_camera_keeps_screen_active() {
    let mut tracker = VideoPublicationTracker::default();
    let session_id = Uuid::new_v4();
    let room_id = Uuid::new_v4();
    let now = Instant::now();
    let camera = key_frame_datagram(MediaDatagramKind::CameraFrame, room_id);
    let screen = screen_datagram(room_id);

    assert_eq!(
        tracker.inspect_at(session_id, &camera, level_0_camera_limit(), now),
        VideoAdmission::Forward
    );
    assert_eq!(
        tracker.inspect_at(session_id, &screen, level_0_screen_limit(), now),
        VideoAdmission::Forward
    );

    tracker.remove_source(session_id, room_id, MediaDatagramKind::CameraFrame);

    assert_eq!(tracker.active_source_count(now), 1);
}

#[test]
fn leaving_presence_removes_all_its_sources() {
    let mut tracker = VideoPublicationTracker::default();
    let session_id = Uuid::new_v4();
    let room_id = Uuid::new_v4();
    let now = Instant::now();
    let camera = key_frame_datagram(MediaDatagramKind::CameraFrame, room_id);
    let screen = screen_datagram(room_id);

    assert_eq!(
        tracker.inspect_at(session_id, &camera, level_0_camera_limit(), now),
        VideoAdmission::Forward
    );
    assert_eq!(
        tracker.inspect_at(session_id, &screen, level_0_screen_limit(), now),
        VideoAdmission::Forward
    );

    tracker.remove_presences(&[presence(session_id, room_id)]);

    assert_eq!(tracker.active_source_count(now), 0);
}

#[test]
fn system_audio_requires_screen_and_pins_track_until_stop() {
    let mut tracker = VideoPublicationTracker::default();
    let session = Uuid::new_v4();
    let room = Uuid::new_v4();
    let track = Uuid::new_v4();
    let other = Uuid::new_v4();
    let now = Instant::now();
    assert!(!tracker.admit_system_audio(session, room, track, 100, now));
    assert_eq!(
        tracker.inspect_at(
            session,
            &key_frame_datagram(MediaDatagramKind::CameraFrame, room),
            level_0_camera_limit(),
            now
        ),
        VideoAdmission::Forward
    );
    assert!(!tracker.admit_system_audio(session, room, track, 100, now));
    let screen = screen_datagram(room);
    assert_eq!(
        tracker.inspect_at(session, &screen, level_0_screen_limit(), now),
        VideoAdmission::Forward
    );
    assert!(!tracker.admit_system_audio(other, room, track, 100, now));
    assert!(!tracker.admit_system_audio(session, other, track, 100, now));
    assert!(!tracker.admit_system_audio(session, room, Uuid::nil(), 100, now));
    assert!(tracker.admit_system_audio(session, room, track, 100, now));
    assert!(!tracker.admit_system_audio(session, room, other, 100, now));
    assert!(!tracker.admit_system_audio(session, room, track, 48_001, now));
    tracker.remove_source(session, room, MediaDatagramKind::ScreenFrame);
    assert!(!tracker.admit_system_audio(session, room, track, 100, now));
    assert_eq!(
        tracker.inspect_at(session, &screen, level_0_screen_limit(), now),
        VideoAdmission::Forward
    );
    assert!(tracker.admit_system_audio(session, room, other, 100, now));
    tracker.remove_presences(&[presence(session, room)]);
    assert!(!tracker.admit_system_audio(session, room, other, 100, now));
}

#[test]
fn system_audio_survives_static_screen_and_keeps_track_authorization() {
    let mut tracker = VideoPublicationTracker::default();
    let session = Uuid::new_v4();
    let room = Uuid::new_v4();
    let track = Uuid::new_v4();
    let started = Instant::now();
    let mut screen = screen_datagram(room);
    assert_eq!(
        tracker.inspect_at(session, &screen, level_0_screen_limit(), started),
        VideoAdmission::Forward
    );

    assert!(tracker.admit_system_audio(
        session,
        room,
        track,
        100,
        started + Duration::from_secs(9)
    ));
    let expired = started + Duration::from_secs(10);
    assert!(tracker.admit_system_audio(session, room, track, 100, expired));
    assert_eq!(
        tracker.inspect_at(session, &screen, level_0_screen_limit(), expired),
        VideoAdmission::Drop(VideoDropReason::DuplicateFrame)
    );
    assert!(tracker.admit_system_audio(session, room, track, 100, expired));

    screen.sequence += 1;
    assert_eq!(
        tracker.inspect_at(session, &screen, level_0_screen_limit(), expired),
        VideoAdmission::Forward
    );
    assert!(tracker.admit_system_audio(session, room, track, 100, expired));
    assert!(!tracker.admit_system_audio(session, room, Uuid::new_v4(), 100, expired));
}

#[test]
fn reconnect_preserves_video_debt_and_audio_budget_but_resets_source_state() {
    let mut tracker = VideoPublicationTracker::default();
    let now = Instant::now();
    let old = presence(Uuid::new_v4(), Uuid::new_v4());
    let kind = MediaDatagramKind::ScreenFrame;
    let limit = level_0_screen_limit();
    let mut screen = screen_datagram(old.room_id);
    screen.payload.resize(600_000, 0);
    tracker.prepare_publication(&old, kind, now);
    assert_eq!(
        tracker.inspect_at(old.session_id, &screen, limit, now),
        VideoAdmission::Forward
    );
    let track = Uuid::new_v4();
    assert!(tracker.admit_system_audio(old.session_id, old.room_id, track, 48_000, now));
    tracker.remove_presences_at(std::slice::from_ref(&old), now);
    let mut next = old.clone();
    next.session_id = Uuid::new_v4();
    next.room_id = Uuid::new_v4();
    screen.room_id = next.room_id;
    tracker.prepare_publication(&next, kind, now);
    assert!(!tracker.admit_system_audio(next.session_id, next.room_id, track, 1, now));
    assert_eq!(tracker.publications[0].budget.bits, Some(-1_800_000));
    assert_eq!(
        tracker.inspect_at(next.session_id, &screen, limit, now),
        VideoAdmission::Drop(VideoDropReason::BitrateLimitExceeded {
            max_bitrate_bps: 1_500_000,
            frame_bytes: 600_000
        })
    );
    let mut small = screen_datagram(next.room_id);
    small.sequence = screen.sequence + 1;
    assert_eq!(
        tracker.inspect_at(next.session_id, &small, limit, now),
        VideoAdmission::Forward
    );
    assert!(!tracker.admit_system_audio(
        next.session_id,
        next.room_id,
        Uuid::new_v4(),
        48_000,
        now
    ));
    assert!(tracker.retained_budgets.is_empty());
}
