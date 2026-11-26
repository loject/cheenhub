//! Контракты REST для временных подписок сервера.

use serde::{Deserialize, Serialize};

/// Тело временного POST /servers/{id}/subscriptions (удалить вместе с REST).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateServerSubscriptionRequest {
    /// Сумма в минимальных единицах.
    pub amount_cents: i64,
    /// ISO 4217; default 'RUB'.
    pub currency: Option<String>,
}
