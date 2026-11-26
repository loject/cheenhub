//! Инфраструктурный слой подписок сервера.

mod entities;
mod in_memory;
mod postgres;

use async_trait::async_trait;
use uuid::Uuid;

use crate::features::server_subscriptions::domain::ServerSubscription;

pub(crate) use in_memory::InMemoryServerSubscriptionStore;
pub(crate) use postgres::PostgresServerSubscriptionStore;

/// Изменение подписки и число активных подписок, зафиксированное вместе с записью.
pub(crate) struct SubscriptionChange {
    /// Созданная или отменённая подписка.
    pub(crate) subscription: ServerSubscription,
    /// Число активных подписок сразу после изменения.
    pub(crate) active_count: u32,
}

/// Конфликт создания подписки: у пользователя уже есть активная подписка на сервер.
#[derive(Debug)]
pub(crate) struct ActiveSubscriptionExists;

impl std::fmt::Display for ActiveSubscriptionExists {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("user already has an active subscription on this server")
    }
}

impl std::error::Error for ActiveSubscriptionExists {}

/// Граница хранилища подписок сервера.
#[async_trait]
pub(crate) trait ServerSubscriptionStore: Send + Sync {
    /// Удаляет остаточные записи после успешного удаления сервера.
    ///
    /// PostgreSQL выполняет очистку каскадно при удалении сервера; отдельное
    /// in-memory-хранилище должно удалить записи явно.
    async fn cleanup_deleted_server(&self, server_id: &Uuid) -> anyhow::Result<()>;

    /// Считает активные подписки сервера.
    async fn count_active_subscriptions(&self, server_id: &Uuid) -> anyhow::Result<u32>;

    /// Перечисляет серверы с активными подписками данного пользователя.
    async fn active_server_ids(&self, user_id: &Uuid) -> anyhow::Result<Vec<Uuid>>;

    /// Атомарно создаёт активную подписку и читает обновлённый счётчик.
    ///
    /// Возвращает ошибку при уже существующей активной подписке пользователя на сервер.
    async fn create_active(
        &self,
        server_id: Uuid,
        user_id: Uuid,
        amount_cents: i64,
        currency: String,
    ) -> anyhow::Result<SubscriptionChange>;

    /// Атомарно отменяет подписку и читает обновлённый счётчик.
    ///
    /// Строка сохраняется с `canceled_at`. `None` означает отсутствие активной подписки.
    async fn cancel_active(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
    ) -> anyhow::Result<Option<SubscriptionChange>>;
}
