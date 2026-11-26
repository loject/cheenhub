//! Значения лимитов качества по умолчанию при отсутствии серверных лимитов.
//!
//! Базовые константы разделены по источникам, чтобы DM-fallback не зависел от
//! тарифных констант контрактов: серверные значения приходят в
//! [`cheenhub_contracts::ServerLimits`] и применяются поверх этих дефолтов.

use cheenhub_contracts::ServerLimits;

/// Целевой битрейт Opus-микрофона при отсутствии серверных лимитов.
pub(crate) const DEFAULT_VOICE_AUDIO_BITRATE_BPS: u32 = 32_000;
/// Предельный битрейт видео камеры при отсутствии серверных лимитов.
pub(crate) const DEFAULT_CAMERA_BITRATE_BPS: u32 = 700_000;
/// Предельный битрейт демонстрации экрана при отсутствии серверных лимитов.
pub(crate) const DEFAULT_SCREEN_SHARE_BITRATE_BPS: u32 = 1_500_000;

/// Возвращает предельный битрейт демонстрации экрана в Мбит/с для панели выбора.
///
/// Учитывает серверные лимиты текущего уровня сервера; при отсутствии лимитов
/// возвращает DM-fallback.
pub(crate) fn effective_screen_share_limit_mbps(limits: Option<ServerLimits>) -> f64 {
    limits
        .map(|limits| f64::from(limits.screen_share_bitrate_max_bps) / 1_000_000.0)
        .unwrap_or(f64::from(DEFAULT_SCREEN_SHARE_BITRATE_BPS) / 1_000_000.0)
}

#[cfg(test)]
mod tests;
