//! Контракты уровней серверов и соответствующих лимитов качества.

use serde::{Deserialize, Serialize};

/// Лимиты качества по уровню сервера.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerLimits {
    /// Максимальный битрейт Opus-аудио сервера в битах в секунду.
    pub audio_bitrate_max_bps: u32,
    /// Максимальный битрейт камеры в битах в секунду.
    pub camera_bitrate_max_bps: u32,
    /// Максимальный битрейт совместного экрана в битах в секунду.
    pub screen_share_bitrate_max_bps: u32,
}

/// Ответ на GET /servers/{id}/tier и тело realtime-событий уровня сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerTierResponse {
    /// Числовой уровень сервера (0–3).
    pub level: u8,
    /// Количество активных подписок.
    pub active_subscription_count: u32,
    /// Лимиты качества для данного уровня.
    pub limits: ServerLimits,
}

#[cfg(test)]
mod tests;
