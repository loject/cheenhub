//! Обновление лимитов активных серверных присутствий и медиамаршрутов.

use cheenhub_contracts::ServerLimits;
use uuid::Uuid;

use super::{Arc, HashMap, HashSet, PresenceRegistry};

impl PresenceRegistry {
    /// Применяет новые лимиты ко всем активным присутствиям указанного сервера.
    ///
    /// Канонические записи и read indexes обновляются под mutex реестра.
    /// Возвращает число изменённых подключений.
    pub(in crate::features::voice_chat::infrastructure) async fn update_server_limits(
        &self,
        server_id: &Uuid,
        limits: ServerLimits,
        audio_bitrate_bps: u32,
    ) -> usize {
        let mut state = self.state.lock().await;
        let presences = state
            .server_rooms
            .get(server_id)
            .into_iter()
            .flatten()
            .filter_map(|target| state.rooms.get(target))
            .flat_map(HashMap::values)
            .cloned()
            .collect::<Vec<_>>();
        let changed = presences.len();
        let mut affected = HashSet::new();
        let mut updated_presences = Vec::with_capacity(changed);
        for current in presences {
            current.microphone_budget.set_limit(audio_bitrate_bps);
            if current.video_limits == Some(limits) {
                continue;
            }
            let mut updated = (*current).clone();
            updated.video_limits = Some(limits);
            let updated = Arc::new(updated);
            let target = updated.target();
            state
                .by_stream
                .insert(updated.realtime_stream_id, Arc::clone(&updated));
            state
                .rooms
                .get_mut(&target)
                .expect("active presence belongs to room")
                .insert(updated.session_id, Arc::clone(&updated));
            affected.insert(target);
            updated_presences.push(updated);
        }
        self.publish_rooms(&state, affected);
        for presence in updated_presences {
            self.index.insert_stream(presence);
        }
        changed
    }
}
