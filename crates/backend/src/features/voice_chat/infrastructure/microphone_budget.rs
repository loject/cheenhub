//! Серверный бюджет полезной нагрузки Opus одной голосовой сессии.

use std::sync::Mutex;
use std::time::Instant;

use crate::features::server_subscriptions::domain::DEFAULT_SERVER_AUDIO_BITRATE_BPS;

const NANOS_PER_SECOND: u128 = 1_000_000_000;
const BURST_SECONDS: u128 = 2;

/// Общий бюджет микрофона для основного транспорта и дополнительного uplink.
///
/// Использует монотонное серверное время, не доверяет timestamp и track ID клиента.
#[derive(Debug)]
pub(crate) struct MicrophoneBudget(Mutex<Budget>);

#[derive(Debug)]
struct Budget {
    rate: u32,
    available: u128,
    updated: Instant,
}

impl Default for MicrophoneBudget {
    fn default() -> Self {
        Self(Mutex::new(Budget::new(
            DEFAULT_SERVER_AUDIO_BITRATE_BPS,
            Instant::now(),
        )))
    }
}

impl MicrophoneBudget {
    /// Создаёт независимый бюджет аудиопотока с заданным пределом.
    pub(crate) fn new(rate: u32) -> Self {
        Self(Mutex::new(Budget::new(rate, Instant::now())))
    }

    /// Возвращает действующую ставку бюджета для переноса при повторном входе.
    pub(super) fn limit(&self) -> u32 {
        self.0.lock().expect("microphone budget mutex").rate
    }

    /// Меняет эффективный битрейт без сброса накопленного бюджета.
    pub(crate) fn set_limit(&self, rate: u32) {
        self.0
            .lock()
            .expect("microphone budget mutex")
            .set_limit(rate, Instant::now());
    }

    /// Списывает фактический размер Opus payload; превышение бюджета отклоняется.
    pub(crate) fn admit(&self, payload_bytes: usize) -> bool {
        self.0
            .lock()
            .expect("microphone budget mutex")
            .admit(payload_bytes, Instant::now())
    }
}

impl Budget {
    fn new(rate: u32, now: Instant) -> Self {
        Self {
            rate,
            available: Self::capacity(rate),
            updated: now,
        }
    }

    fn capacity(rate: u32) -> u128 {
        u128::from(rate) * BURST_SECONDS * NANOS_PER_SECOND
    }

    fn replenish(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.updated).as_nanos();
        self.available = self
            .available
            .saturating_add(elapsed.saturating_mul(u128::from(self.rate)))
            .min(Self::capacity(self.rate));
        self.updated = self.updated.max(now);
    }

    fn set_limit(&mut self, rate: u32, now: Instant) {
        self.replenish(now);
        self.rate = rate;
        self.available = self.available.min(Self::capacity(rate));
    }

    fn admit(&mut self, bytes: usize, now: Instant) -> bool {
        self.replenish(now);
        let cost = (bytes as u128).saturating_mul(8 * NANOS_PER_SECOND);
        if self.rate == 0 || cost > self.available {
            return false;
        }
        self.available -= cost;
        true
    }
}

#[cfg(test)]
mod tests;
