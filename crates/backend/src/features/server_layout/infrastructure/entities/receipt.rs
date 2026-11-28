//! Запись хранилища организации серверов.

use sea_orm::entity::prelude::*;

/// Строка постоянного хранилища.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "user_server_layout_operations")]
pub struct Model {
    /// Владелец конфигурации.
    #[sea_orm(primary_key, auto_increment = false)]
    pub user_id: Uuid,
    /// Идентификатор выполненного действия.
    #[sea_orm(primary_key, auto_increment = false)]
    pub operation_id: Uuid,
    /// Параметры выполненного действия.
    pub payload: Json,
    /// Время сохранения действия.
    pub applied_at: DateTimeUtc,
}

/// Связи сущности, не используемые данным адаптером.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
