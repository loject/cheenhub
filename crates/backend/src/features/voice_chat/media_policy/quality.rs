//! Согласование действующего видеолимита и накопленного бюджета публикации.

use super::*;
use cheenhub_contracts::ServerLimits;
use std::sync::Arc;

impl VideoPublicationTracker {
    /// Пересчитывает накопленный бюджет по прежней ставке перед сменой тарифа.
    pub(in crate::features::voice_chat) fn update_server_limits(
        &mut self,
        server_id: Uuid,
        limits: ServerLimits,
        now: Instant,
    ) {
        for publication in &mut self.publications {
            if publication.server_id != Some(server_id) {
                continue;
            }
            let rate = match publication.key.kind {
                MediaDatagramKind::CameraFrame => limits.camera_bitrate_max_bps,
                MediaDatagramKind::ScreenFrame => limits.screen_share_bitrate_max_bps,
                _ => continue,
            };
            publication.budget.update_rate(rate, now);
        }
        self.update_retained_limits(server_id, limits, now);
    }
}

impl InMemoryVoicePresenceStore {
    pub(super) fn current_video_limit(
        &self,
        previous: &VoicePresence,
        kind: MediaDatagramKind,
    ) -> Option<(Arc<VoicePresence>, VideoBitrateLimit)> {
        let current = self.presence_for_stream(&previous.realtime_stream_id, &previous.user_id)?;
        if current.session_id != previous.session_id
            || current.target() != previous.target()
            || !Arc::ptr_eq(&current.microphone_budget, &previous.microphone_budget)
        {
            return None;
        }
        let media_kind = match kind {
            MediaDatagramKind::CameraFrame => "camera",
            MediaDatagramKind::ScreenFrame => "screen",
            _ => return None,
        };
        let limit = super::super::media::video_bitrate_limit_for(&current, media_kind)?;
        Some((current, limit))
    }
}
