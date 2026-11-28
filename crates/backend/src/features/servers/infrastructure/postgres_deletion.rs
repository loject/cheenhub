//! Транзакционное удаление сервера и определение затронутых участников.

use super::entities::{server_members, servers};
use sea_orm::{
    ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QuerySelect, TransactionTrait,
};
use uuid::Uuid;

/// Блокирует сервер до чтения участников и удаления каскадных записей.
/// Принятие приглашения использует ту же блокировку строки.
pub(super) async fn delete_owned_server(
    database: &DatabaseConnection,
    server_id: &Uuid,
    owner_user_id: &Uuid,
) -> anyhow::Result<Option<Vec<Uuid>>> {
    let transaction = database.begin().await?;
    if servers::Entity::find_by_id(*server_id)
        .filter(servers::Column::OwnerUserId.eq(*owner_user_id))
        .lock_exclusive()
        .one(&transaction)
        .await?
        .is_none()
    {
        transaction.rollback().await?;
        return Ok(None);
    }
    let mut affected_users = server_members::Entity::find()
        .filter(server_members::Column::ServerId.eq(*server_id))
        .filter(server_members::Column::LeftAt.is_null())
        .all(&transaction)
        .await?
        .into_iter()
        .map(|member| member.user_id)
        .collect::<Vec<_>>();
    affected_users.push(*owner_user_id);
    affected_users.sort_unstable();
    affected_users.dedup();
    let result = servers::Entity::delete_many()
        .filter(servers::Column::Id.eq(*server_id))
        .filter(servers::Column::OwnerUserId.eq(*owner_user_id))
        .exec(&transaction)
        .await?;
    anyhow::ensure!(
        result.rows_affected == 1,
        "locked server {server_id} disappeared during deletion"
    );
    if !crate::features::auth::infrastructure::system_account::delete(&transaction, *server_id)
        .await?
    {
        anyhow::bail!("deleted server {server_id} had no system account");
    }
    transaction.commit().await?;
    tracing::debug!(%server_id, affected_users = affected_users.len(), "deleted server with membership snapshot");
    Ok(Some(affected_users))
}

#[cfg(test)]
mod tests;
