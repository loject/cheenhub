//! Запись хранилища организации серверов.

use sea_orm::entity::prelude::*;

/// Строка постоянного хранилища.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "user_server_layouts")]
pub struct Model {
    /// Владелец персональной конфигурации.
    #[sea_orm(primary_key, auto_increment = false)]
    pub user_id: Uuid,
    /// Подтверждённая ревизия.
    pub revision: i64,
    /// Упорядоченные элементы конфигурации.
    pub items: Json,
}

/// Связи сущности, не используемые данным адаптером.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
