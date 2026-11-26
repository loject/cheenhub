//! Доменные модели подписок сервера.

use cheenhub_contracts::ServerLimits;
use chrono::{DateTime, Utc};
use uuid::Uuid;

/// Значение по умолчанию для новых серверов (предел уровня 0).
pub(crate) const DEFAULT_SERVER_AUDIO_BITRATE_BPS: u32 = 32_000;

/// Уровень сервера, зависящий от количества активных подписок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServerLevel {
    /// Уровень 0: 0 активных подписок.
    Level0,
    /// Уровень 1: 1–4 активных подписок.
    Level1,
    /// Уровень 2: 5–19 активных подписок.
    Level2,
    /// Уровень 3: 20+ активных подписок.
    Level3,
}

impl ServerLevel {
    /// Возвращает уровень сервера по количеству активных подписок.
    ///
    /// Границы: 0 → 0; 1–4 → 1; 5–19 → 2; 20+ → 3.
    pub(crate) fn from_active_subscription_count(count: u32) -> Self {
        match count {
            0 => Self::Level0,
            1..=4 => Self::Level1,
            5..=19 => Self::Level2,
            _ => Self::Level3,
        }
    }

    /// Возвращает лимиты качества для уровня.
    pub(crate) fn limits(self) -> ServerLimits {
        match self {
            Self::Level0 => ServerLimits {
                audio_bitrate_max_bps: 32_000,
                camera_bitrate_max_bps: 700_000,
                screen_share_bitrate_max_bps: 1_500_000,
            },
            Self::Level1 => ServerLimits {
                audio_bitrate_max_bps: 48_000,
                camera_bitrate_max_bps: 1_200_000,
                screen_share_bitrate_max_bps: 2_500_000,
            },
            Self::Level2 => ServerLimits {
                audio_bitrate_max_bps: 64_000,
                camera_bitrate_max_bps: 2_000_000,
                screen_share_bitrate_max_bps: 4_000_000,
            },
            Self::Level3 => ServerLimits {
                audio_bitrate_max_bps: 96_000,
                camera_bitrate_max_bps: 3_000_000,
                screen_share_bitrate_max_bps: 6_000_000,
            },
        }
    }

    /// Возвращает численный код уровня (0–3).
    pub(crate) fn as_u8(self) -> u8 {
        match self {
            Self::Level0 => 0,
            Self::Level1 => 1,
            Self::Level2 => 2,
            Self::Level3 => 3,
        }
    }
}

/// Статус подписки сервера.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubscriptionStatus {
    /// Подписка активна.
    Active,
    /// Подписка отменена.
    Canceled,
}

impl SubscriptionStatus {
    /// Возвращает стабильное строковое представление статуса.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Canceled => "canceled",
        }
    }

    /// Парсит строковый статус подписки.
    ///
    /// Возвращает `None` для неопознанных значений.
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "active" => Some(Self::Active),
            "canceled" => Some(Self::Canceled),
            _ => None,
        }
    }
}

/// Данные подписки сервера.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServerSubscription {
    /// Стабильный идентификатор подписки.
    pub(crate) id: Uuid,
    /// Сервер, к которому относится подписка.
    pub(crate) server_id: Uuid,
    /// Пользователь, оплативший подписку.
    pub(crate) user_id: Uuid,
    /// Сумма в минимальных единицах валюты.
    pub(crate) amount_cents: i64,
    /// Код валюты ISO 4217.
    pub(crate) currency: String,
    /// Статус подписки.
    pub(crate) status: SubscriptionStatus,
    /// Время начала подписки.
    pub(crate) started_at: DateTime<Utc>,
    /// Время отмены; `None` для активных подписок.
    pub(crate) canceled_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests;
