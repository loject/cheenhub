//! Серверная проверка бюджета и авторизации голосовых медиадорожек.

use cheenhub_contracts::media::MediaAudioSource;
use tracing::debug;
use uuid::Uuid;

use super::super::infrastructure::VoicePresence;
use crate::state::AppState;

/// Проверяет авторизацию источника и независимый бюджет аудиопотока.
pub(super) async fn admit_audio(
    state: &AppState,
    presence: &VoicePresence,
    source: Option<MediaAudioSource>,
    track_id: Uuid,
    payload_bytes: usize,
) -> bool {
    let admitted = if source == Some(MediaAudioSource::System) {
        state
            .voice_presence_store
            .admit_system_audio(
                presence.session_id,
                presence.room_id,
                track_id,
                payload_bytes,
            )
            .await
    } else {
        presence.microphone_budget.admit(payload_bytes)
    };
    if !admitted {
        debug!(session_id = %presence.session_id, room_id = %presence.room_id, ?source, payload_bytes, "dropping unauthorized or over-budget audio frame");
    }
    admitted
}
