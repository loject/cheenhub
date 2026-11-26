//! Создаёт таблицу server_subscriptions.

use sea_orm_migration::prelude::*;

const ACTIVE_SUBSCRIPTION_INDEX: &str = "idx_server_subscriptions_active_server_user";

/// Миграция подписок сервера.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ServerSubscriptions::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ServerSubscriptions::Id)
                            .uuid()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(ServerSubscriptions::ServerId)
                            .uuid()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ServerSubscriptions::UserId)
                            .uuid()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ServerSubscriptions::AmountCents)
                            .big_integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ServerSubscriptions::Currency)
                            .string_len(3)
                            .not_null()
                            .default("RUB"),
                    )
                    .col(
                        ColumnDef::new(ServerSubscriptions::Status)
                            .string_len(16)
                            .not_null()
                            .default("active"),
                    )
                    .col(
                        ColumnDef::new(ServerSubscriptions::StartedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ServerSubscriptions::CanceledAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_server_subscriptions_server")
                            .from(ServerSubscriptions::Table, ServerSubscriptions::ServerId)
                            .to(Servers::Table, Servers::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_server_subscriptions_user")
                            .from(ServerSubscriptions::Table, ServerSubscriptions::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // История отмен сохраняется; уникальность нужна только для активной подписки.
        manager
            .create_index(
                Index::create()
                    .name(ACTIVE_SUBSCRIPTION_INDEX)
                    .table(ServerSubscriptions::Table)
                    .col(ServerSubscriptions::ServerId)
                    .col(ServerSubscriptions::UserId)
                    .unique()
                    .if_not_exists()
                    .and_where(Expr::col(ServerSubscriptions::Status).eq("active"))
                    .to_owned(),
            )
            .await?;
        for (name, column) in [
            (
                "idx_server_subscriptions_server",
                ServerSubscriptions::ServerId,
            ),
            ("idx_server_subscriptions_user", ServerSubscriptions::UserId),
        ] {
            manager
                .create_index(
                    Index::create()
                        .name(name)
                        .table(ServerSubscriptions::Table)
                        .col(column)
                        .if_not_exists()
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name(ACTIVE_SUBSCRIPTION_INDEX)
                    .table(ServerSubscriptions::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(ServerSubscriptions::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}

#[derive(DeriveIden)]
enum Servers {
    Table,
    Id,
}

#[derive(DeriveIden)]
enum ServerSubscriptions {
    Table,
    Id,
    ServerId,
    UserId,
    AmountCents,
    Currency,
    Status,
    StartedAt,
    CanceledAt,
}
