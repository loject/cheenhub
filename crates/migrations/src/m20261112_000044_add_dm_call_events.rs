//! Системные события звонков внутри истории личных сообщений.

use sea_orm_migration::prelude::*;

/// Добавляет тип события, дедупликацию и адресную видимость.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(DmMessages::Table)
                    .add_column(ColumnDef::new(DmMessages::CallEvent).json_binary())
                    .add_column(
                        ColumnDef::new(DmMessages::CountsAsUnread)
                            .boolean()
                            .not_null()
                            .default(true),
                    )
                    .add_column(ColumnDef::new(DmMessages::CallEventId).uuid())
                    .add_column(ColumnDef::new(DmMessages::VisibleToUserId).uuid())
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_dm_messages_call_event_id_unique")
                    .table(DmMessages::Table)
                    .col(DmMessages::CallEventId)
                    .unique()
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name("idx_dm_messages_call_event_id_unique")
                    .table(DmMessages::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(DmMessages::Table)
                    .drop_column(DmMessages::CallEvent)
                    .drop_column(DmMessages::CountsAsUnread)
                    .drop_column(DmMessages::CallEventId)
                    .drop_column(DmMessages::VisibleToUserId)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum DmMessages {
    Table,
    CallEvent,
    CountsAsUnread,
    CallEventId,
    VisibleToUserId,
}
