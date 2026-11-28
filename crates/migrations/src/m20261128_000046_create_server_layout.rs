//! Хранилище персонального порядка серверов и идемпотентных операций.

use sea_orm_migration::prelude::*;

/// Добавляет постоянную идентичность экземпляра и персональные конфигурации.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Instance::Table)
                    .col(
                        ColumnDef::new(Instance::Slot)
                            .integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(Instance::Id).uuid().not_null())
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table(Layout::Table)
                    .col(
                        ColumnDef::new(Layout::UserId)
                            .uuid()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(Layout::Revision).big_integer().not_null())
                    .col(ColumnDef::new(Layout::Items).json_binary().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .from(Layout::Table, Layout::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table(Receipt::Table)
                    .col(ColumnDef::new(Receipt::UserId).uuid().not_null())
                    .col(ColumnDef::new(Receipt::OperationId).uuid().not_null())
                    .col(ColumnDef::new(Receipt::Payload).json_binary().not_null())
                    .col(
                        ColumnDef::new(Receipt::AppliedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .primary_key(
                        Index::create()
                            .col(Receipt::UserId)
                            .col(Receipt::OperationId),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(Receipt::Table, Receipt::UserId)
                            .to(Layout::Table, Layout::UserId)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_user_server_layout_operations_applied_at")
                    .table(Receipt::Table)
                    .col(Receipt::AppliedAt)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Receipt::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(Layout::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(Instance::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum Instance {
    #[sea_orm(iden = "server_layout_instance")]
    Table,
    Slot,
    Id,
}

#[derive(DeriveIden)]
enum Layout {
    #[sea_orm(iden = "user_server_layouts")]
    Table,
    UserId,
    Revision,
    Items,
}

#[derive(DeriveIden)]
enum Receipt {
    #[sea_orm(iden = "user_server_layout_operations")]
    Table,
    UserId,
    OperationId,
    Payload,
    AppliedAt,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
