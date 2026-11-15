//! Применение состояний личного звонка и защита от запоздалых lifecycle-ответов.

use cheenhub_contracts::realtime::{DirectCallSnapshot, DirectCallState};
use dioxus::prelude::*;

use super::{DirectCallHandle, DirectCallUiState, ENDED_STATE_VISIBLE_MS};

impl DirectCallHandle {
    /// Сохраняет локальное владение личным звонком и применяет его снимок.
    pub(super) fn apply_local_snapshot(&self, call: DirectCallSnapshot) {
        let mut owned_call_id = self.owned_call_id;
        owned_call_id.set(Some(call.call_id.clone()));
        self.apply_snapshot(call);
    }

    /// Применяет снимок звонка, игнорируя устаревшие события и ответы.
    pub(super) fn apply_snapshot(&self, call: DirectCallSnapshot) {
        if call.state == DirectCallState::Ended {
            let current_state = self.state();
            let stale = matches!(current_state, DirectCallUiState::Starting { .. })
                || self
                    .current_call()
                    .is_some_and(|current| current.call_id != call.call_id);
            if stale {
                debug!(call_id = %call.call_id, "ignored stale ended direct call state");
                return;
            }
            if self
                .current_call()
                .is_some_and(|current| current.call_id == call.call_id)
                && self.busy()
            {
                let mut busy = self.busy;
                busy.set(false);
                debug!(call_id = %call.call_id, "released direct call action lock after ended event");
            }
        }
        if call.state == DirectCallState::Active
            && self.owned_call_id.peek().as_deref() != Some(call.call_id.as_str())
        {
            info!(call_id = %call.call_id, "dismissed direct call active on another device");
            if self
                .current_call()
                .is_none_or(|current| current.call_id == call.call_id)
            {
                let mut state = self.state;
                state.set(DirectCallUiState::Idle);
            }
            return;
        }
        info!(
            call_id = %call.call_id,
            conversation_id = %call.conversation_id,
            state = ?call.state,
            end_reason = ?call.end_reason,
            "applying direct call lifecycle state"
        );
        let target = self.target_for(&call);
        if call.state == DirectCallState::Active && call.answered_at.is_none() {
            warn!(
                call_id = %call.call_id,
                conversation_id = %call.conversation_id,
                "active direct call is missing answered_at; duration will use started_at"
            );
        }
        let mut state = self.state;
        state.set(DirectCallUiState::Call(call.clone()));

        match call.state {
            DirectCallState::Active => {
                if !self
                    .voice
                    .state()
                    .active_target()
                    .is_some_and(|active| active.matches(&target))
                {
                    self.voice.join(target);
                }
            }
            DirectCallState::Ended => {
                if self.owned_call_id.peek().as_deref() == Some(call.call_id.as_str()) {
                    let mut owned_call_id = self.owned_call_id;
                    owned_call_id.set(None);
                }
                if self
                    .voice
                    .state()
                    .active_target()
                    .is_some_and(|active| active.matches(&target))
                {
                    self.voice.leave();
                }
                let mut ended_state = self.state;
                let call_id = call.call_id;
                spawn(async move {
                    crate::features::runtime::sleep_ms(ENDED_STATE_VISIBLE_MS).await;
                    if matches!(
                        ended_state(),
                        DirectCallUiState::Call(current)
                            if current.call_id == call_id && current.state == DirectCallState::Ended
                    ) {
                        ended_state.set(DirectCallUiState::Idle);
                    }
                });
            }
            DirectCallState::Ringing => {}
        }
    }

    /// Сохраняет ошибку команды, только если она относится к текущему звонку.
    pub(super) fn apply_action_error(
        &self,
        call: DirectCallSnapshot,
        error: String,
        action: &'static str,
    ) {
        warn!(
            %error,
            call_id = %call.call_id,
            conversation_id = %call.conversation_id,
            %action,
            "direct call action failed"
        );
        if self.current_call().as_ref() != Some(&call) {
            debug!(call_id = %call.call_id, %action, "ignored stale direct call action failure");
            return;
        }
        let mut state = self.state;
        state.set(DirectCallUiState::Error {
            target: None,
            call: Some(call),
            message: "Не удалось выполнить действие со звонком. Проверь соединение и повтори."
                .to_owned(),
        });
    }

    /// Возвращает снимок звонка из текущего состояния интерфейса.
    pub(super) fn current_call(&self) -> Option<DirectCallSnapshot> {
        match self.state() {
            DirectCallUiState::Call(call) => Some(call),
            DirectCallUiState::Error {
                call: Some(call), ..
            } => Some(call),
            _ => None,
        }
    }

    fn target_for(&self, call: &DirectCallSnapshot) -> super::super::state::VoiceRoomTarget {
        super::super::state::VoiceRoomTarget::direct_message(
            call.conversation_id.clone(),
            self.peer_nickname(call),
        )
    }
}
