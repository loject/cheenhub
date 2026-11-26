//! Postgres-хранилище подписок сервера.

use async_trait::async_trait;
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    IntoActiveModel, PaginatorTrait, QueryFilter, QuerySelect, TransactionTrait,
};
use uuid::Uuid;

use super::{ServerSubscriptionStore, SubscriptionChange};
use crate::features::server_subscriptions::domain::{ServerSubscription, SubscriptionStatus};
use crate::features::server_subscriptions::infrastructure::entities::server_subscriptions;
use crate::features::servers::infrastructure::lock_server_row_for_update;

/// Postgres-хранилище подписок сервера.
pub(crate) struct PostgresServerSubscriptionStore {
    database: DatabaseConnection,
}

impl PostgresServerSubscriptionStore {
    /// Создаёт Postgres-хранилище подписок сервера.
    pub(crate) fn new(database: DatabaseConnection) -> Self {
        Self { database }
    }
}

#[async_trait]
impl ServerSubscriptionStore for PostgresServerSubscriptionStore {
    async fn cleanup_deleted_server(&self, _server_id: &Uuid) -> anyhow::Result<()> {
        // Внешний ключ удаляет записи в транзакции удаления сервера.
        Ok(())
    }

    async fn count_active_subscriptions(&self, server_id: &Uuid) -> anyhow::Result<u32> {
        count_active(&self.database, server_id).await
    }

    async fn active_server_ids(&self, user_id: &Uuid) -> anyhow::Result<Vec<Uuid>> {
        Ok(server_subscriptions::Entity::find()
            .select_only()
            .column(server_subscriptions::Column::ServerId)
            .filter(server_subscriptions::Column::UserId.eq(*user_id))
            .filter(server_subscriptions::Column::Status.eq(SubscriptionStatus::Active.as_str()))
            .into_tuple()
            .all(&self.database)
            .await?)
    }

    async fn create_active(
        &self,
        server_id: Uuid,
        user_id: Uuid,
        amount_cents: i64,
        currency: String,
    ) -> anyhow::Result<SubscriptionChange> {
        // Вторая активная подписка отклоняется частичным уникальным индексом
        // idx_server_subscriptions_active_server_user.
        let model = server_subscriptions::Model {
            id: Uuid::new_v4(),
            server_id,
            user_id,
            amount_cents,
            currency,
            status: SubscriptionStatus::Active.as_str().to_owned(),
            started_at: Utc::now(),
            canceled_at: None,
        }
        .into_active_model();
        let transaction = self.database.begin().await?;
        // Блокировка строки сервера сериализует изменения подписок сервера
        // на уровне PostgreSQL: конкурирующие транзакции дожидаются друг друга
        // и видят уже зафиксированные изменения.
        let server_locked = lock_server_row_for_update(&transaction, server_id).await?;
        if !server_locked {
            return Err(anyhow::anyhow!("server {server_id} is missing"));
        }
        let subscription = to_domain(
            model
                .insert(&transaction)
                .await
                .map_err(classify_create_error)?,
        )?;
        let active_count = count_active(&transaction, &server_id).await?;
        transaction.commit().await?;

        Ok(SubscriptionChange {
            subscription,
            active_count,
        })
    }

    async fn cancel_active(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
    ) -> anyhow::Result<Option<SubscriptionChange>> {
        let transaction = self.database.begin().await?;
        // Сериализация подписок сервера внутри транзакции: см. create_active.
        let server_locked = lock_server_row_for_update(&transaction, *server_id).await?;
        if !server_locked {
            return Ok(None);
        }
        let canceled_at = Utc::now();

        // Атомарная отмена: условие статуса и запись времени выполняются в одном
        // запросе, поэтому параллельные отмены не проходят обе.
        let rows = server_subscriptions::Entity::update_many()
            .col_expr(
                server_subscriptions::Column::Status,
                sea_orm::sea_query::Expr::value(SubscriptionStatus::Canceled.as_str().to_owned()),
            )
            .col_expr(
                server_subscriptions::Column::CanceledAt,
                sea_orm::sea_query::Expr::value(Some(canceled_at)),
            )
            .filter(server_subscriptions::Column::ServerId.eq(*server_id))
            .filter(server_subscriptions::Column::UserId.eq(*user_id))
            .filter(server_subscriptions::Column::Status.eq(SubscriptionStatus::Active.as_str()))
            .exec_with_returning(&transaction)
            .await?;

        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        let subscription = to_domain(row)?;
        let active_count = count_active(&transaction, server_id).await?;
        transaction.commit().await?;

        Ok(Some(SubscriptionChange {
            subscription,
            active_count,
        }))
    }
}

fn classify_create_error(error: sea_orm::DbErr) -> anyhow::Error {
    if let sea_orm::DbErr::Exec(sea_orm::RuntimeErr::SqlxError(sqlx_error)) = &error
        && let sea_orm::SqlxError::Database(db) = sqlx_error.as_ref()
        && db.code().as_deref() == Some("23505")
        && db.constraint() == Some("idx_server_subscriptions_active_server_user")
    {
        return super::ActiveSubscriptionExists.into();
    }
    error.into()
}

async fn count_active<C: ConnectionTrait>(db: &C, server_id: &Uuid) -> anyhow::Result<u32> {
    let count = server_subscriptions::Entity::find()
        .filter(server_subscriptions::Column::ServerId.eq(*server_id))
        .filter(server_subscriptions::Column::Status.eq(SubscriptionStatus::Active.as_str()))
        .count(db)
        .await?;
    Ok(u32::try_from(count)?)
}

fn to_domain(row: server_subscriptions::Model) -> anyhow::Result<ServerSubscription> {
    let status = SubscriptionStatus::parse(&row.status)
        .ok_or_else(|| anyhow::anyhow!("unknown subscription status: {}", row.status))?;

    Ok(ServerSubscription {
        id: row.id,
        server_id: row.server_id,
        user_id: row.user_id,
        amount_cents: row.amount_cents,
        currency: row.currency,
        status,
        started_at: row.started_at,
        canceled_at: row.canceled_at,
    })
}

#[cfg(test)]
mod tests;
