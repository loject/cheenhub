//! Проверка базовых лимитов видео личного звонка.

use uuid::Uuid;

use crate::features::voice_chat::infrastructure::{VoicePresence, VoicePresenceTargetKind};
use crate::features::voice_chat::media::video_bitrate_limit_for;

use super::support::presence;

#[test]
fn dm_target_uses_level_0_limits() {
    let presence = VoicePresence {
        target_kind: VoicePresenceTargetKind::DirectMessage,
        ..presence(Uuid::new_v4(), Uuid::new_v4())
    };

    let camera = video_bitrate_limit_for(&presence, "camera").unwrap();
    let screen = video_bitrate_limit_for(&presence, "screen").unwrap();

    assert_eq!(camera.max_bitrate_bps, 700_000);
    assert_eq!(screen.max_bitrate_bps, 1_500_000);
}

#[test]
fn video_budget_refills_at_previous_rate_before_upgrade() {
    use super::super::{VideoPublication, VideoPublicationKey};
    use cheenhub_contracts::media::MediaDatagramKind;
    use std::time::{Duration, Instant};

    let now = Instant::now();
    let mut publication = VideoPublication::new(
        VideoPublicationKey {
            session_id: Uuid::new_v4(),
            room_id: Uuid::new_v4(),
            kind: MediaDatagramKind::CameraFrame,
        },
        now,
    );
    publication.budget.update_rate(700_000, now);
    publication.budget.bits = Some(0);

    publication
        .budget
        .update_rate(3_000_000, now + Duration::from_secs(1));
    assert_eq!(publication.budget.bits, Some(700_000));
    publication
        .budget
        .update_rate(3_000_000, now + Duration::from_secs(2));
    assert_eq!(publication.budget.bits, Some(3_700_000));
    publication
        .budget
        .update_rate(700_000, now + Duration::from_secs(2));
    assert_eq!(publication.budget.bits, Some(1_400_000));
}

#[tokio::test]
async fn admission_uses_new_limit_even_with_old_presence_snapshot() {
    use super::super::{VideoAdmission, VideoDropReason};
    use super::support::key_frame_datagram;
    use crate::features::server_subscriptions::domain::ServerLevel;
    use crate::features::voice_chat::infrastructure::InMemoryVoicePresenceStore;
    use cheenhub_contracts::media::MediaDatagramKind;

    let store = InMemoryVoicePresenceStore::default();
    let mut old = presence(Uuid::new_v4(), Uuid::new_v4());
    let low = ServerLevel::Level0.limits();
    let mut high = low;
    high.camera_bitrate_max_bps = 3_000_000;
    old.video_limits = Some(high);
    store.try_join(old.clone(), false).await.unwrap();
    let previous = store
        .presence_for_stream(&old.realtime_stream_id, &old.user_id)
        .unwrap();
    store
        .update_server_limits(&old.server_id, low, low.audio_bitrate_max_bps)
        .await;

    let mut frame = key_frame_datagram(MediaDatagramKind::CameraFrame, old.room_id);
    frame.payload.resize(400_000, 0);
    assert!(matches!(
        store
            .inspect_video_datagram(old.session_id, &frame, &previous)
            .await,
        VideoAdmission::Drop(VideoDropReason::BitrateLimitExceeded {
            max_bitrate_bps: 700_000,
            ..
        })
    ));
}
