//! Инфраструктура присутствия голосового чата.

use cheenhub_contracts::{ServerLimits, realtime::VoiceDeviceKind};
use chrono::{DateTime, Utc};
use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use tokio::sync::Mutex;
use uuid::Uuid;

use super::media_policy::VideoPublicationTracker;
use network_quality_rate_limit::NetworkQualityRateLimiter;

mod direct_calls;
mod microphone_budget;
mod network_quality_rate_limit;
pub(crate) use microphone_budget::MicrophoneBudget;
mod presence_index;
mod presence_registry;
mod room_invites;
mod uplink;

pub(crate) use direct_calls::{
    DirectCall, DirectCallStoreError, DirectCallTransition, InMemoryDirectCallStore,
};
pub(crate) use presence_index::MediaRouteSnapshot;
use presence_registry::PresenceRegistry;
pub(crate) use room_invites::{
    InMemoryVoiceRoomInviteStore, VoiceRoomInvite, VoiceRoomInviteStoreError,
};
pub(crate) use uplink::{
    ConsumeMicrophoneUplinkGrantError, MicrophoneUplinkBinding, MicrophoneUplinkGrant,
};

/// In-memory-хранилище голосового присутствия для активных потоков realtime-модуля.
#[derive(Default)]
pub(crate) struct InMemoryVoicePresenceStore {
    /// Канонические записи присутствия и их read indexes.
    presence: PresenceRegistry,
    /// Слабые ссылки на очереди рассылки; завершённые публикации не удерживают комнаты.
    snapshot_publications: Mutex<HashMap<VoicePresenceTarget, Weak<Mutex<()>>>>,
    /// Одноразовые разрешения на подключение microphone uplink.
    microphone_uplink_grants: Mutex<Vec<MicrophoneUplinkGrant>>,
    /// Активные привязки дополнительных microphone uplink-сессий.
    microphone_uplink_bindings: Mutex<HashMap<Uuid, MicrophoneUplinkBinding>>,
    /// Ограничитель частоты публикации network quality.
    network_quality_rate_limiter: Mutex<NetworkQualityRateLimiter>,
    #[cfg(test)]
    /// Счётчик вызовов перечисления участников для проверок локальности чтения.
    room_participants_calls: AtomicUsize,
    /// Состояние активных видеоисточников.
    pub(super) video_publications: Mutex<VideoPublicationTracker>,
}

/// Активная запись присутствия в голосовой комнате.
#[derive(Debug, Clone)]
pub(crate) struct VoicePresence {
    /// Актуальные лимиты видео серверной комнаты. `None` использует уровень 0.
    pub(crate) video_limits: Option<ServerLimits>,
    /// Общий бюджет Opus-микрофона, сохраняемый при изменении качества.
    pub(crate) microphone_budget: Arc<MicrophoneBudget>,
    /// Явный выбор микрофона, действующий до выхода или замены присутствия.
    pub(crate) microphone_enabled: bool,
    /// Отключено ли входящее воспроизведение по выбору пользователя.
    pub(crate) output_muted: bool,
    /// Поток realtime-модуля, которому принадлежит это присутствие и который используется для очистки при отключении.
    pub(crate) realtime_stream_id: Uuid,
    /// Аутентифицированная сессия WebTransport, получающая медиадатаграммы.
    pub(crate) session_id: Uuid,
    /// Auth-сессия устройства: разные вкладки одной сессии требуют подтверждения замены.
    pub(crate) auth_session_id: Uuid,
    /// Тип устройства, показываемый рядом с отдельным голосовым подключением.
    pub(crate) device_kind: VoiceDeviceKind,
    /// Максимальная версия медиапротокола этого подключения.
    pub(crate) voice_protocol_version: u8,
    /// Тип цели голосового присутствия.
    pub(crate) target_kind: VoicePresenceTargetKind,
    /// Сервер, содержащий присоединенную комнату.
    pub(crate) server_id: Uuid,
    /// Идентификатор присоединенной комнаты.
    pub(crate) room_id: Uuid,
    /// Пользователь, вошедший в комнату.
    pub(crate) user_id: Uuid,
    /// Снимок ника пользователя.
    pub(crate) nickname: String,
    /// Снимок публичного URL аватара.
    pub(crate) avatar_url: Option<String>,
    /// Время присоединения.
    pub(crate) joined_at: DateTime<Utc>,
}

/// Тип цели голосового присутствия.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum VoicePresenceTargetKind {
    /// Серверная голосовая комната.
    Server,
    /// Голосовой звонок личного диалога.
    DirectMessage,
}

/// Причина, по которой переход между голосовыми устройствами требует подтверждения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceJoinConflict {
    /// Другое устройство уже находится в иной голосовой цели либо в личном звонке.
    DeviceTransitionConfirmationRequired,
    /// Другая вкладка с той же auth-сессией уже владеет голосовым присутствием.
    SameAuthSessionConfirmationRequired,
}

/// Ключ цели голосового присутствия.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct VoicePresenceTarget {
    /// Тип цели.
    pub(crate) kind: VoicePresenceTargetKind,
    /// Маршрутный идентификатор цели.
    pub(crate) server_id: Uuid,
    /// Идентификатор комнаты или личного диалога.
    pub(crate) room_id: Uuid,
}

impl InMemoryVoicePresenceStore {
    /// Обновляет лимиты активных серверных присутствий и медиамаршрутов.
    pub(crate) async fn update_server_limits(
        &self,
        server_id: &Uuid,
        limits: ServerLimits,
        audio_bitrate_bps: u32,
    ) -> usize {
        let mut publications = self.video_publications.lock().await;
        let updated = self
            .presence
            .update_server_limits(server_id, limits, audio_bitrate_bps)
            .await;
        publications.update_server_limits(*server_id, limits, std::time::Instant::now());
        updated
    }

    /// Возвращает общий mutex для незавершённых публикаций снимка одной комнаты.
    ///
    /// Вызывающий держит lock от чтения актуального снимка до завершения fanout.
    /// Комнаты независимы; слабые ссылки удаляются при следующем обращении.
    pub(crate) async fn snapshot_publication_lock(
        &self,
        target: VoicePresenceTarget,
    ) -> Arc<Mutex<()>> {
        let mut publications = self.snapshot_publications.lock().await;
        publications.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = publications.get(&target).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(Mutex::new(()));
        publications.insert(target, Arc::downgrade(&lock));
        lock
    }

    /// Атомарно обновляет выбор микрофона активного владельца потока.
    ///
    /// Возвращает цель и признак изменения; `None` означает отсутствие соответствующего
    /// присутствия. Неизменившийся выбор не требует повторного fanout.
    pub(crate) async fn set_microphone_enabled(
        &self,
        stream_id: &Uuid,
        user_id: &Uuid,
        room_id: &Uuid,
        enabled: bool,
    ) -> Option<(VoicePresenceTarget, bool)> {
        self.presence
            .set_microphone_enabled(stream_id, user_id, room_id, enabled)
            .await
    }

    /// Атомарно обновляет входящий звук активного владельца realtime-потока.
    ///
    /// Возвращает цель и признак изменения; `None` означает отсутствие
    /// соответствующего присутствия или несовпадение его владельца и комнаты.
    pub(crate) async fn set_output_muted(
        &self,
        stream_id: &Uuid,
        user_id: &Uuid,
        room_id: &Uuid,
        output_muted: bool,
    ) -> Option<(VoicePresenceTarget, bool)> {
        self.presence
            .set_output_muted(stream_id, user_id, room_id, output_muted)
            .await
    }

    /// Атомарно подключает устройство либо сообщает о необходимости подтверждения.
    /// При отказе состояние комнат и их read indexes не изменяется.
    pub(crate) async fn try_join(
        &self,
        presence: VoicePresence,
        confirm_disconnect_other_devices: bool,
    ) -> Result<Vec<VoicePresence>, VoiceJoinConflict> {
        let mut publications = self.video_publications.lock().await;
        let removed = self
            .presence
            .try_join(presence, confirm_disconnect_other_devices)
            .await?;
        publications.remove_presences(&removed);
        drop(publications);
        Ok(self.remove_presence(removed).await)
    }

    /// Совместимость с прежними фикстурами присутствия.
    #[cfg(test)]
    pub(crate) async fn join(&self, presence: VoicePresence) -> Vec<VoicePresence> {
        let mut publications = self.video_publications.lock().await;
        let removed = self.presence.join(presence).await;
        publications.remove_presences(&removed);
        drop(publications);
        self.revoke_microphone_uplinks_for(&removed).await;
        self.clear_network_quality_rate_limits_for(&removed).await;

        removed
    }

    /// Удаляет присутствие для одного потока realtime-модуля.
    pub(crate) async fn leave_realtime_stream(
        &self,
        realtime_stream_id: &Uuid,
    ) -> Vec<VoicePresence> {
        let mut publications = self.video_publications.lock().await;
        let removed = self
            .presence
            .leave_realtime_stream(realtime_stream_id)
            .await;
        publications.remove_presences(&removed);
        drop(publications);
        self.remove_presence(removed).await
    }

    /// Удаляет присутствие для одного потока realtime-модуля в одной комнате.
    pub(crate) async fn leave_room(
        &self,
        realtime_stream_id: &Uuid,
        target_kind: VoicePresenceTargetKind,
        server_id: &Uuid,
        room_id: &Uuid,
    ) -> Vec<VoicePresence> {
        let mut publications = self.video_publications.lock().await;
        let removed = self
            .presence
            .leave_room(realtime_stream_id, target_kind, server_id, room_id)
            .await;
        publications.remove_presences(&removed);
        drop(publications);
        self.remove_presence(removed).await
    }

    /// Завершает медиаприсутствие участников личного диалога после блокировки.
    pub(crate) async fn remove_direct_conversation(
        &self,
        conversation_id: &Uuid,
    ) -> Vec<VoicePresence> {
        let mut publications = self.video_publications.lock().await;
        let removed = self
            .presence
            .remove_target(VoicePresenceTarget {
                kind: VoicePresenceTargetKind::DirectMessage,
                server_id: *conversation_id,
                room_id: *conversation_id,
            })
            .await;
        publications.remove_presences(&removed);
        drop(publications);
        self.remove_presence(removed).await
    }

    /// Удаляет голосовое присутствие только в комнатах указанного сервера.
    ///
    /// Личные звонки и присутствие на других серверах сохраняются; связанные
    /// uplink-разрешения и состояние видеопубликаций очищаются вместе с presence.
    pub(crate) async fn remove_server(&self, server_id: &Uuid) -> Vec<VoicePresence> {
        let mut publications = self.video_publications.lock().await;
        let removed = self.presence.remove_server(server_id).await;
        publications.remove_presences(&removed);
        drop(publications);
        self.remove_presence(removed).await
    }

    /// Удаляет присутствие и связанные медиаресурсы только одной серверной комнаты.
    pub(crate) async fn remove_server_room(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
    ) -> Vec<VoicePresence> {
        let mut publications = self.video_publications.lock().await;
        let removed = self
            .presence
            .remove_target(VoicePresenceTarget {
                kind: VoicePresenceTargetKind::Server,
                server_id: *server_id,
                room_id: *room_id,
            })
            .await;
        publications.remove_presences(&removed);
        drop(publications);
        self.remove_presence(removed).await
    }

    /// Удаляет все записи присутствия одного пользователя в одной комнате (kick).
    pub(crate) async fn kick_user_from_room(
        &self,
        user_id: &Uuid,
        server_id: &Uuid,
        room_id: &Uuid,
    ) -> Vec<VoicePresence> {
        self.remove_server_user(user_id, server_id, Some(*room_id))
            .await
    }

    /// Отзывает медиамаршруты всех устройств пользователя на указанном сервере.
    ///
    /// Присутствие на других серверах и в личных звонках сохраняется.
    pub(crate) async fn remove_server_member(
        &self,
        user_id: &Uuid,
        server_id: &Uuid,
    ) -> Vec<VoicePresence> {
        self.remove_server_user(user_id, server_id, None).await
    }

    async fn remove_server_user(
        &self,
        user_id: &Uuid,
        server_id: &Uuid,
        room_id: Option<Uuid>,
    ) -> Vec<VoicePresence> {
        let mut publications = self.video_publications.lock().await;
        let removed = self
            .presence
            .remove_server_user(user_id, server_id, room_id)
            .await;
        publications.remove_presences(&removed);
        drop(publications);
        self.remove_presence(removed).await
    }

    async fn remove_presence(&self, removed: Vec<VoicePresence>) -> Vec<VoicePresence> {
        self.revoke_microphone_uplinks_for(&removed).await;
        self.clear_network_quality_rate_limits_for(&removed).await;

        removed
    }

    /// Перечисляет активных участников одной комнаты.
    pub(crate) async fn room_participants(
        &self,
        target_kind: VoicePresenceTargetKind,
        server_id: &Uuid,
        room_id: &Uuid,
    ) -> Vec<VoicePresence> {
        #[cfg(test)]
        self.room_participants_calls.fetch_add(1, Ordering::Relaxed);
        self.presence
            .room_participants(target_kind, server_id, room_id)
            .await
    }

    /// Перечисляет активных участников одного сервера, сгруппированных по комнатам.
    pub(crate) async fn server_room_participants(
        &self,
        server_id: &Uuid,
    ) -> Vec<(Uuid, Vec<VoicePresence>)> {
        self.presence.server_room_participants(server_id).await
    }

    /// Возвращает присутствие пользователя для регрессионных тестов.
    #[cfg(test)]
    pub(crate) fn room_presence_for_user(
        &self,
        target_kind: VoicePresenceTargetKind,
        room_id: &Uuid,
        user_id: &Uuid,
    ) -> Option<Arc<VoicePresence>> {
        self.presence
            .room_presence_for_user(target_kind, room_id, user_id)
    }

    /// Прежний поиск по пользователю, сохранённый только для регрессионных фикстур.
    #[cfg(test)]
    pub(crate) fn media_route(
        &self,
        target_kind: VoicePresenceTargetKind,
        room_id: &Uuid,
        user_id: &Uuid,
    ) -> Option<MediaRouteSnapshot> {
        self.presence.media_route(target_kind, room_id, user_id)
    }

    /// Возвращает маршрут строго конкретной транспортной сессии отправителя.
    pub(crate) fn media_route_for_session(
        &self,
        target_kind: VoicePresenceTargetKind,
        room_id: &Uuid,
        session_id: &Uuid,
        user_id: &Uuid,
    ) -> Option<MediaRouteSnapshot> {
        self.presence
            .media_route_for_session(target_kind, room_id, session_id, user_id)
    }

    /// Возвращает присутствие, принадлежащее указанному realtime-потоку и пользователю.
    pub(crate) fn presence_for_stream(
        &self,
        realtime_stream_id: &Uuid,
        user_id: &Uuid,
    ) -> Option<Arc<VoicePresence>> {
        self.presence
            .presence_for_stream(realtime_stream_id, user_id)
    }

    /// Обновляет никнейм в активных записях присутствия одного пользователя и возвращает затронутые идентификаторы комнат.
    pub(crate) async fn update_user_nickname(
        &self,
        user_id: &Uuid,
        nickname: String,
    ) -> Vec<VoicePresenceTarget> {
        self.presence.update_user_nickname(user_id, nickname).await
    }

    /// Обновляет URL аватара в активных записях присутствия одного пользователя и возвращает затронутые идентификаторы комнат.
    pub(crate) async fn update_user_avatar(
        &self,
        user_id: &Uuid,
        avatar_url: Option<String>,
    ) -> Vec<VoicePresenceTarget> {
        self.presence.update_user_avatar(user_id, avatar_url).await
    }

    /// Возвращает число активных голосовых подключений без объединения по пользователю.
    ///
    /// Учитываются комнаты серверов и личные звонки. Отдельное подключение для
    /// отправки микрофона присутствием не является и в счётчик не попадает.
    pub(crate) async fn active_voice_connection_count(&self) -> usize {
        self.presence.active_voice_connection_count().await
    }
}

impl VoicePresence {
    /// Возвращает ключ цели присутствия.
    pub(crate) fn target(&self) -> VoicePresenceTarget {
        VoicePresenceTarget {
            kind: self.target_kind,
            server_id: self.server_id,
            room_id: self.room_id,
        }
    }
}

impl VoicePresenceTarget {
    /// Возвращает маршрутный идентификатор для payload'ов старого формата.
    pub(crate) fn route_id(self) -> Uuid {
        self.server_id
    }
}

#[cfg(test)]
mod tests;
