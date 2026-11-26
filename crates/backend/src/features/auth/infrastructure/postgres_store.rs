//! Подключение и обслуживание постоянного хранилища аутентификации.

use chrono::{DateTime, Utc};
use sea_orm::DatabaseConnection;

/// Постоянное хранилище аутентификации в PostgreSQL.
pub(crate) struct PostgresAuthStore {
    /// Общее подключение для адаптеров инфраструктуры аутентификации.
    pub(super) database: DatabaseConnection,
    /// Отдельный пул транзакций advisory lock, не занимающих соединения рабочих запросов.
    pub(super) lifecycle_database: DatabaseConnection,
}

impl PostgresAuthStore {
    /// Создаёт хранилище с общим подключением PostgreSQL.
    pub(crate) fn new(database: DatabaseConnection) -> Self {
        let options = database.get_postgres_connection_pool().connect_options();
        let pool = sea_orm::sqlx::postgres::PgPoolOptions::new()
            .max_connections(4)
            .acquire_timeout(std::time::Duration::from_secs(5))
            .connect_lazy_with((*options).clone());
        let lifecycle_database = sea_orm::SqlxPostgresConnector::from_sqlx_postgres_pool(pool);
        tracing::debug!("configured dedicated account lifecycle lock pool");
        Self {
            database,
            lifecycle_database,
        }
    }

    /// Удаляет порцию истёкших desktop OAuth и browser-handoff вместе с временными данными.
    pub(crate) async fn cleanup_desktop_oauth(&self, now: DateTime<Utc>) -> anyhow::Result<u64> {
        super::postgres_desktop_oauth_cleanup::cleanup(&self.database, now).await
    }
}
