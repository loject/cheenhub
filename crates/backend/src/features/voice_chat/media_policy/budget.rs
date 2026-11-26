//! Учёт трафика независимо от последовательности кадров и авторизации аудиодорожки.

use super::super::infrastructure::{MicrophoneBudget, VoicePresenceTargetKind};
use super::*;
use cheenhub_contracts::ServerLimits;

// Запас покрывает погашение долга даже после снижения максимального тарифа.
const RETENTION: Duration = Duration::from_secs(30);

pub(super) struct VideoBudget {
    pub(super) bits: Option<i128>,
    rate: Option<u32>,
    updated: Instant,
}

impl VideoBudget {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            bits: None,
            rate: None,
            updated: now,
        }
    }

    pub(super) fn update_rate(&mut self, rate: u32, now: Instant) {
        let old_rate = self.rate.unwrap_or(rate);
        let old_capacity = i128::from(old_rate) * i128::from(VIDEO_BURST_SECONDS);
        let capacity = i128::from(rate) * i128::from(VIDEO_BURST_SECONDS);
        let elapsed = now.saturating_duration_since(self.updated).as_nanos();
        let replenished = elapsed.saturating_mul(u128::from(old_rate)) / 1_000_000_000;
        self.bits = Some(
            self.bits
                .unwrap_or(old_capacity)
                .saturating_add(i128::try_from(replenished).unwrap_or(i128::MAX))
                .min(old_capacity)
                .min(capacity),
        );
        self.rate = Some(rate);
        self.updated = self.updated.max(now);
    }
}

pub(super) struct RetainedBudget {
    user_id: Uuid,
    auth_session_id: Uuid,
    kind: MediaDatagramKind,
    server_id: Option<Uuid>,
    video: VideoBudget,
    audio: Option<MicrophoneBudget>,
    expires: Instant,
}

impl VideoPublicationTracker {
    /// Удаляет авторизацию источников, сохраняя только учёт трафика устройства.
    pub(in crate::features::voice_chat) fn remove_presences(&mut self, removed: &[VoicePresence]) {
        self.remove_presences_at(removed, Instant::now());
    }

    pub(super) fn remove_presences_at(&mut self, removed: &[VoicePresence], now: Instant) {
        self.retained_budgets.retain(|entry| entry.expires > now);
        let retained = &mut self.retained_budgets;
        self.publications.retain_mut(|publication| {
            let Some(presence) = removed.iter().find(|presence| {
                publication.key.session_id == presence.session_id
                    && publication.key.room_id == presence.room_id
            }) else {
                return true;
            };
            retained.retain(|entry| {
                !(entry.user_id == presence.user_id
                    && entry.auth_session_id == presence.auth_session_id
                    && entry.kind == publication.key.kind)
            });
            retained.push(RetainedBudget {
                user_id: presence.user_id,
                auth_session_id: presence.auth_session_id,
                kind: publication.key.kind,
                server_id: publication.server_id,
                video: std::mem::replace(&mut publication.budget, VideoBudget::new(now)),
                audio: publication.system_audio.budget.take(),
                expires: now + RETENTION,
            });
            false
        });
    }

    /// Восстанавливает бюджет устройства перед первым кадром новой публикации.
    pub(super) fn prepare_publication(
        &mut self,
        presence: &VoicePresence,
        kind: MediaDatagramKind,
        now: Instant,
    ) {
        let key = VideoPublicationKey {
            session_id: presence.session_id,
            room_id: presence.room_id,
            kind,
        };
        if self.publications.iter().any(|entry| entry.key == key) {
            return;
        }
        self.retained_budgets.retain(|entry| entry.expires > now);
        let mut publication = VideoPublication::new(key, now);
        publication.server_id =
            (presence.target_kind == VoicePresenceTargetKind::Server).then_some(presence.server_id);
        if let Some(index) = self.retained_budgets.iter().position(|entry| {
            entry.user_id == presence.user_id
                && entry.auth_session_id == presence.auth_session_id
                && entry.kind == kind
        }) {
            let entry = self.retained_budgets.swap_remove(index);
            publication.budget = entry.video;
            publication.system_audio.budget = entry.audio;
            tracing::debug!(user_id = %presence.user_id, session_id = %presence.session_id, ?kind, "restored video source traffic budget");
        }
        self.publications.push(publication);
    }

    pub(super) fn update_retained_limits(
        &mut self,
        server_id: Uuid,
        limits: ServerLimits,
        now: Instant,
    ) {
        self.retained_budgets.retain(|entry| entry.expires > now);
        for entry in &mut self.retained_budgets {
            if entry.server_id != Some(server_id) {
                continue;
            }
            let rate = match entry.kind {
                MediaDatagramKind::CameraFrame => limits.camera_bitrate_max_bps,
                MediaDatagramKind::ScreenFrame => limits.screen_share_bitrate_max_bps,
                _ => continue,
            };
            entry.video.update_rate(rate, now);
        }
    }
}
