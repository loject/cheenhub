//! Жизненный цикл join-операций голосового подключения и обработка их результатов.

use cheenhub_contracts::realtime::RejectionCode;
use dioxus::prelude::*;

use crate::features::realtime::RealtimeError;
use uuid::Uuid;

use super::VoiceMediaSession;
use super::actions::{JoinedVoiceRoom, ensure_current_user_present};
use super::{
    JOIN_RESPONSE_TIMEOUT_MS, VoiceConnectionHandle, VoiceConnectionState, VoiceJoinConfirmation,
    VoiceRoomTarget, VoiceRoomTargetKind,
};

impl VoiceConnectionHandle {
    /// Отменяет предложение сменить голосовое устройство.
    pub(crate) fn dismiss_join_confirmation(&self) {
        let mut confirmation = self.join_confirmation;
        confirmation.set(None);
    }

    /// Повторяет запрос с явным подтверждением отключения предыдущего устройства.
    pub(crate) fn confirm_join_conflict(&self) {
        let mut confirmation = self.join_confirmation;
        let Some(confirmation) = confirmation.write().take() else {
            return;
        };
        self.join_with_confirmation(confirmation.target, true);
    }

    /// Начинает новую join-операцию и возвращает её поколение.
    ///
    /// Новая операция инвалидирует накопленный битрейт realtime-событий: более свежее
    /// значение приходит только после следующего realtime-события, поэтому ответ join
    /// с таким значением не должен быть отброшен.
    pub(super) fn next_join_generation(&self) -> u64 {
        let next = self.join_generation.get() + 1;
        self.join_generation.set(next);
        self.quality_revision.set(None);
        self.realtime_bitrate.borrow_mut().take();
        self.realtime_video_limits.borrow_mut().take();
        next
    }

    /// Отбрасывает запоздавшие публикации качества, если уже принят более новый снимок.
    pub(crate) fn accept_quality_revision(&self, revision: Option<u64>) -> bool {
        match (self.quality_revision.get(), revision) {
            (Some(current), Some(incoming)) if incoming < current => false,
            (_, Some(incoming)) => {
                self.quality_revision.set(Some(incoming));
                true
            }
            (Some(_), None) => false,
            (None, None) => true,
        }
    }

    fn prepare_join_quality(&self, revision: Option<u64>) {
        if let Some(incoming) = revision
            && self
                .quality_revision
                .get()
                .is_none_or(|current| incoming >= current)
        {
            self.quality_revision.set(Some(incoming));
            self.realtime_bitrate.borrow_mut().take();
            self.realtime_video_limits.borrow_mut().take();
        }
    }

    /// Запоминает битрейт, применённый realtime-событием, для одного сервера.
    pub(crate) fn record_realtime_bitrate(&self, server_id: &str, bitrate_bps: u32) {
        self.realtime_bitrate
            .borrow_mut()
            .replace((server_id.to_owned(), bitrate_bps));
    }

    /// Применяет актуальные видеолимиты и защищает их от позднего ответа join.
    pub(crate) fn apply_realtime_video_limits(
        &self,
        server_id: &str,
        limits: cheenhub_contracts::ServerLimits,
    ) {
        self.realtime_video_limits
            .borrow_mut()
            .replace((server_id.to_owned(), limits));
        self.camera.set_limits(Some(limits));
        self.screen_share.set_limits(Some(limits));
    }

    fn apply_joined_video_limits(
        &self,
        target: &VoiceRoomTarget,
        limits: Option<cheenhub_contracts::ServerLimits>,
    ) {
        let limits = match target.kind {
            VoiceRoomTargetKind::Server => self
                .realtime_video_limits
                .borrow()
                .as_ref()
                .filter(|(server_id, _)| server_id == &target.server_id)
                .map(|(_, limits)| *limits)
                .or(limits),
            VoiceRoomTargetKind::DirectMessage => limits,
        };
        self.camera.set_limits(limits);
        self.screen_share.set_limits(limits);
    }

    /// Возвращает последний битрейт, применённый realtime-событием, если он относится к серверу.
    pub(super) fn realtime_bitrate_for(&self, server_id: &str) -> Option<u32> {
        self.realtime_bitrate
            .borrow()
            .as_ref()
            .filter(|(recorded_server_id, _)| recorded_server_id == server_id)
            .map(|(_, bitrate_bps)| *bitrate_bps)
    }

    /// Выбирает битрейт для ответа join, не отменяя свежее realtime-значение.
    pub(super) fn effective_joined_bitrate_bps(
        &self,
        target: &VoiceRoomTarget,
        joined_bitrate_bps: u32,
    ) -> u32 {
        // Ответ join может дождаться более свежего значения, доставленного ещё до него.
        match target.kind {
            VoiceRoomTargetKind::Server => self
                .realtime_bitrate_for(&target.server_id)
                .unwrap_or(joined_bitrate_bps),
            VoiceRoomTargetKind::DirectMessage => joined_bitrate_bps,
        }
    }

    /// Возвращает, относится ли поколение к текущей join-операции.
    pub(super) fn is_current_join_generation(&self, generation: u64) -> bool {
        self.join_generation.get() == generation
    }

    /// Применяет ошибку join-запроса, если операция всё ещё актуальна.
    pub(super) fn apply_join_failure(
        &self,
        target: &VoiceRoomTarget,
        join_generation: u64,
        error: RealtimeError,
    ) {
        if !self.is_current_join_generation(join_generation)
            || !(self.state().is_connecting_to(target)
                || (self.state().is_connected_to(target)
                    && self.media_session_id_for(target).is_none()))
        {
            info!(
                target_kind = ?target.kind,
                server_id = %target.server_id,
                room_id = %target.room_id,
                join_generation,
                current_generation = self.join_generation.get(),
                "ignored stale voice room join failure"
            );
            return;
        }
        warn!(
            %error,
            target_kind = ?target.kind,
            server_id = %target.server_id,
            room_id = %target.room_id,
            "failed to join voice room"
        );
        let conflict = match error.rejection_code() {
            Some(RejectionCode::VoiceDeviceConfirmationRequired) => Some(false),
            Some(RejectionCode::VoiceSessionTakeoverConfirmationRequired) => Some(true),
            _ => None,
        };
        if let Some(same_auth_session) = conflict {
            let mut confirmation = self.join_confirmation;
            confirmation.set(Some(VoiceJoinConfirmation {
                target: target.clone(),
                same_auth_session,
            }));
        }
        let mut state = self.state;
        state.set(VoiceConnectionState::Error {
            target: Some(target.clone()),
            message: error.user_message().map(str::to_owned).unwrap_or_else(|| {
                "Не удалось подключиться к голосовой комнате. Проверь соединение и попробуй ещё раз.".to_owned()
            }),
        });
    }

    /// Применяет timeout join-запроса, если операция всё ещё актуальна.
    pub(super) fn apply_join_timeout(&self, target: &VoiceRoomTarget, join_generation: u64) {
        if !self.is_current_join_generation(join_generation)
            || !(self.state().is_connecting_to(target)
                || (self.state().is_connected_to(target)
                    && self.media_session_id_for(target).is_none()))
        {
            info!(
                target_kind = ?target.kind,
                server_id = %target.server_id,
                room_id = %target.room_id,
                join_generation,
                current_generation = self.join_generation.get(),
                "ignored stale voice room join timeout"
            );
            return;
        }
        warn!(
            timeout_ms = JOIN_RESPONSE_TIMEOUT_MS,
            target_kind = ?target.kind,
            server_id = %target.server_id,
            room_id = %target.room_id,
            "voice room join request timed out"
        );
        let mut state = self.state;
        state.set(VoiceConnectionState::Error {
            target: Some(target.clone()),
            message: "Сервер долго не отвечает. Проверь соединение и попробуй ещё раз.".to_owned(),
        });
    }

    /// Применяет ответ на запрос входа в зависимости от того, насколько он устарел.
    pub(super) fn complete_join(
        &self,
        target: &VoiceRoomTarget,
        join_generation: u64,
        joined: JoinedVoiceRoom,
    ) {
        let current_generation = self.join_generation.get();
        if join_generation != current_generation {
            info!(
                target_kind = ?target.kind,
                server_id = %target.server_id,
                room_id = %target.room_id,
                join_generation,
                current_generation,
                "ignored stale voice room join response"
            );
            return;
        }
        let current = self.state();
        let Some(session_id) = Uuid::parse_str(&joined.self_session_id)
            .ok()
            .filter(|session_id| !session_id.is_nil())
        else {
            warn!(
                target_kind = ?target.kind,
                server_id = %target.server_id,
                room_id = %target.room_id,
                "voice join returned invalid primary session id"
            );
            if current.is_connecting_to(target) || current.is_connected_to(target) {
                self.clear_media_session();
                let mut state = self.state;
                state.set(VoiceConnectionState::Error {
                    target: Some(target.clone()),
                    message: "Сервер не подтвердил голосовое подключение.".to_owned(),
                });
            }
            return;
        };
        if self.apply_pending_eviction(
            target,
            &joined.self_session_id,
            &joined.snapshot.participants,
        ) {
            return;
        }
        if current.is_connecting_to(target) {
            self.prepare_join_quality(joined.snapshot.quality_revision);
            let mut media_session = self.media_session;
            media_session.set(Some(VoiceMediaSession {
                target: target.clone(),
                session_id,
            }));
            let audio_bitrate_bps =
                self.effective_joined_bitrate_bps(target, joined.audio_bitrate_bps);
            self.microphone.set_bitrate_bps(audio_bitrate_bps);
            self.apply_joined_video_limits(target, joined.limits);
            let mut snapshot = joined.snapshot;
            if let Some(cached) = self.room_participants(&target.server_id, &target.room_id)
                && cached.iter().any(|participant| {
                    participant.user_id == self.current_user.id
                        && participant.session_id == joined.self_session_id
                })
            {
                // Применяем более поздний ParticipantsChanged только для своей сессии.
                snapshot.participants = cached;
            }
            ensure_current_user_present(
                &mut snapshot.participants,
                &self.current_user,
                self.microphone.voice_enabled(),
                &joined.self_session_id,
            );
            self.apply_room_snapshot(snapshot.clone());
            info!(
                target_kind = ?target.kind,
                server_id = %target.server_id,
                room_id = %target.room_id,
                participants = snapshot.participants.len(),
                "joined voice room"
            );
            let mut state = self.state;
            state.set(VoiceConnectionState::Connected {
                target: target.clone(),
                participants: snapshot.participants,
            });
            return;
        }
        if current.is_connected_to(target) {
            self.prepare_join_quality(joined.snapshot.quality_revision);
            // ParticipantsChanged мог подтвердить присутствие раньше ответа join.
            // Сохранение UUID дополнительно запускает ранее заблокированный медиатракт.
            let mut media_session = self.media_session;
            media_session.set(Some(VoiceMediaSession {
                target: target.clone(),
                session_id,
            }));
            let audio_bitrate_bps =
                self.effective_joined_bitrate_bps(target, joined.audio_bitrate_bps);
            info!(
                target_kind = ?target.kind,
                server_id = %target.server_id,
                room_id = %target.room_id,
                audio_bitrate_bps,
                "applying audio bitrate from late voice room join response"
            );
            self.microphone.set_bitrate_bps(audio_bitrate_bps);
            self.apply_joined_video_limits(target, joined.limits);
            return;
        }
        info!(
            target_kind = ?target.kind,
            server_id = %target.server_id,
            room_id = %target.room_id,
            "ignored stale voice room join response"
        );
    }
}
