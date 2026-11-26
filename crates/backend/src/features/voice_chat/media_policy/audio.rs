//! Авторизация и независимый бюджет системного звука демонстрации.

use std::time::Instant;

use cheenhub_contracts::media::MediaDatagramKind;
use uuid::Uuid;

use super::super::infrastructure::{InMemoryVoicePresenceStore, MicrophoneBudget};
use super::VideoPublicationTracker;

// Браузер кодирует системный звук в 128 кбит/с; оставляем запас для VBR.
const SYSTEM_AUDIO_LIMIT_BPS: u32 = 192_000;

#[derive(Default)]
pub(super) struct SystemAudioAdmission {
    track_id: Option<Uuid>,
    pub(super) budget: Option<MicrophoneBudget>,
}

impl SystemAudioAdmission {
    pub(super) fn clear_track(&mut self) {
        self.track_id = None;
    }

    fn admit(&mut self, track_id: Uuid, bytes: usize) -> bool {
        if track_id.is_nil() || self.track_id.is_some_and(|id| id != track_id) {
            return false;
        }
        if !self
            .budget
            .get_or_insert_with(|| MicrophoneBudget::new(SYSTEM_AUDIO_LIMIT_BPS))
            .admit(bytes)
        {
            return false;
        }
        self.track_id = Some(track_id);
        true
    }
}

impl VideoPublicationTracker {
    pub(super) fn admit_system_audio(
        &mut self,
        session_id: Uuid,
        room_id: Uuid,
        track_id: Uuid,
        bytes: usize,
        _now: Instant,
    ) -> bool {
        self.publications
            .iter_mut()
            .find(|publication| {
                publication.key.session_id == session_id
                    && publication.key.room_id == room_id
                    && publication.key.kind == MediaDatagramKind::ScreenFrame
                    && publication.screen_started
            })
            .is_some_and(|publication| publication.system_audio.admit(track_id, bytes))
    }
}

impl InMemoryVoicePresenceStore {
    /// Разрешает звук только опубликованной демонстрации той же голосовой сессии.
    /// Первый допустимый видеокадр авторизует источник до явной остановки или выхода.
    /// Бюджет сохраняется при остановке и повторном запуске источника.
    pub(in crate::features::voice_chat) async fn admit_system_audio(
        &self,
        session_id: Uuid,
        room_id: Uuid,
        track_id: Uuid,
        bytes: usize,
    ) -> bool {
        self.video_publications.lock().await.admit_system_audio(
            session_id,
            room_id,
            track_id,
            bytes,
            Instant::now(),
        )
    }
}
