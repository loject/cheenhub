//! Периодическое удаление просроченной истории операций персональных конфигураций.

use super::infrastructure::LayoutStore;
use std::{sync::Arc, time::Duration};

/// Очищает историю операций PostgreSQL сразу при запуске и затем каждый час.
/// При ошибке следующая итерация повторяет очистку.
pub(crate) async fn run_receipt_cleanup(store: Arc<LayoutStore>) {
    let mut interval = tokio::time::interval(Duration::from_secs(3600));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        match store.cleanup_expired_receipts(chrono::Utc::now()).await {
            Ok(deleted) if deleted > 0 => {
                tracing::info!(deleted, "removed expired server layout operation receipts")
            }
            Ok(_) => tracing::debug!("server layout receipt cleanup completed"),
            Err(error) => {
                tracing::warn!(%error, "server layout receipt cleanup failed; retrying on next tick")
            }
        }
    }
}
