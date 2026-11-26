//! Расчёт уровня сервера и лимитов качества.

use cheenhub_contracts::ServerTierResponse;
use uuid::Uuid;

use crate::features::server_subscriptions::domain::ServerLevel;
use crate::state::AppState;

/// Возвращает уровень сервера и лимиты качества по количеству активных подписок.
///
/// Подсчёт считает только активные подписки независимо от пользователя: одна
/// активная подписка пользователя на сервере лимитирована хранилищем.
pub(crate) async fn tier_for_server(
    state: &AppState,
    server_id: &Uuid,
) -> anyhow::Result<ServerTierResponse> {
    let active_subscription_count = state
        .subscription_store
        .count_active_subscriptions(server_id)
        .await?;
    Ok(tier_for_count(active_subscription_count))
}

/// Собирает ответ уровня из подтверждённого счётчика подписок.
pub(super) fn tier_for_count(active_subscription_count: u32) -> ServerTierResponse {
    let level = ServerLevel::from_active_subscription_count(active_subscription_count);
    ServerTierResponse {
        level: level.as_u8(),
        active_subscription_count,
        limits: level.limits(),
    }
}
