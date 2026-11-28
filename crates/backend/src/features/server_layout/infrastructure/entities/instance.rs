//! Запись хранилища организации серверов.

use sea_orm::entity::prelude::*;

/// Строка постоянного хранилища.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "server_layout_instance")]
pub struct Model {
    /// Единственная позиция идентичности экземпляра.
    #[sea_orm(primary_key, auto_increment = false)]
    pub slot: i32,
    /// Постоянный UUID экземпляра.
    pub id: Uuid,
}

/// Связи сущности, не используемые данным адаптером.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
