//! Сущность подписки сервера.

use sea_orm::entity::prelude::*;

/// Строка базы данных подписки сервера.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "server_subscriptions")]
pub struct Model {
    /// Стабильный идентификатор подписки.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Сервер, к которому относится подписка.
    pub server_id: Uuid,
    /// Пользователь, оплативший подписку.
    pub user_id: Uuid,
    /// Сумма в минимальных единицах валюты.
    pub amount_cents: i64,
    /// Код валюты ISO 4217.
    pub currency: String,
    /// Статус подписки.
    pub status: String,
    /// Время начала подписки.
    pub started_at: DateTimeUtc,
    /// Время отмены; `None` для активных подписок.
    pub canceled_at: Option<DateTimeUtc>,
}

/// Связи подписки сервера.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
