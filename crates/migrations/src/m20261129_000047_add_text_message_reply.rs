//! Добавляет ссылку на оригинал ответа в текстовой комнате.

use sea_orm_migration::prelude::*;

/// Добавляет необязательный UUID оригинала без сохранения его содержимого.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(TextMessages::Table)
                    .add_column(ColumnDef::new(TextMessages::ReplyToMessageId).uuid().null())
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(TextMessages::Table)
                    .drop_column(TextMessages::ReplyToMessageId)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum TextMessages {
    Table,
    ReplyToMessageId,
}
