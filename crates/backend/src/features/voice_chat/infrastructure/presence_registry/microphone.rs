//! Перенос бюджета микрофона между последовательными подключениями устройства.

use super::{Arc, Duration, Instant, MicrophoneBudget, PresenceState, VoicePresence};

// После паузы длиннее burst новый бюджет не даёт дополнительного преимущества.
const RETENTION: Duration = Duration::from_secs(10);

pub(super) struct RetainedMicrophoneBudget {
    budget: Arc<MicrophoneBudget>,
    expires: Instant,
}

impl PresenceState {
    pub(super) fn retain_microphone_budget(&mut self, presence: &VoicePresence, now: Instant) {
        self.microphone_budgets
            .retain(|_, entry| entry.expires > now);
        self.microphone_budgets.insert(
            (presence.user_id, presence.auth_session_id),
            RetainedMicrophoneBudget {
                budget: Arc::clone(&presence.microphone_budget),
                expires: now + RETENTION,
            },
        );
    }

    pub(super) fn restore_microphone_budget(&mut self, presence: &mut VoicePresence, now: Instant) {
        self.microphone_budgets
            .retain(|_, entry| entry.expires > now);
        if let Some(entry) = self
            .microphone_budgets
            .remove(&(presence.user_id, presence.auth_session_id))
        {
            entry.budget.set_limit(presence.microphone_budget.limit());
            presence.microphone_budget = entry.budget;
            tracing::debug!(user_id = %presence.user_id, session_id = %presence.session_id, "restored microphone budget on voice join");
        }
    }
}
