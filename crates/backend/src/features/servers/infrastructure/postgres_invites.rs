//! Атомарные операции приглашений в Postgres.

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait, sea_query::LockType,
};
use uuid::Uuid;

use super::AcceptInviteOutcome;
use super::entities::{
    server_invite_uses, server_invites, server_member_exclusions, server_members, servers,
};
use crate::features::servers::domain::ServerInvite;

pub(super) async fn list_server_invites_by_creator(
    database: &DatabaseConnection,
    server_id: &Uuid,
    creator_user_id: &Uuid,
) -> anyhow::Result<Vec<ServerInvite>> {
    Ok(server_invites::Entity::find()
        .filter(server_invites::Column::ServerId.eq(*server_id))
        .filter(server_invites::Column::CreatorUserId.eq(*creator_user_id))
        .filter(server_invites::Column::DeletedAt.is_null())
        .order_by_desc(server_invites::Column::CreatedAt)
        .all(database)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub(super) async fn soft_delete_server_invite_created_by(
    database: &DatabaseConnection,
    server_id: &Uuid,
    invite_id: &Uuid,
    creator_user_id: &Uuid,
    deleted_at: DateTime<Utc>,
) -> anyhow::Result<Option<ServerInvite>> {
    let Some(invite) = server_invites::Entity::find_by_id(*invite_id)
        .filter(server_invites::Column::ServerId.eq(*server_id))
        .filter(server_invites::Column::CreatorUserId.eq(*creator_user_id))
        .filter(server_invites::Column::DeletedAt.is_null())
        .one(database)
        .await?
    else {
        return Ok(None);
    };

    // Приглашение и его использования сохраняются: строка нужна, чтобы определить,
    // по какой ссылке пришёл участник сервера.
    let mut active: server_invites::ActiveModel = invite.into();
    active.deleted_at = Set(Some(deleted_at));
    let deleted = active.update(database).await?;

    Ok(Some(deleted.into()))
}

pub(super) async fn accept_server_invite(
    database: &DatabaseConnection,
    invite_id: &Uuid,
    user_id: &Uuid,
    now: DateTime<Utc>,
) -> anyhow::Result<AcceptInviteOutcome> {
    let transaction = database.begin().await?;
    let Some(candidate) = server_invites::Entity::find_by_id(*invite_id)
        .one(&transaction)
        .await?
    else {
        transaction.rollback().await?;
        return Ok(AcceptInviteOutcome::NotFound);
    };
    // Сначала блокируется сервер, затем приглашение: тот же порядок при удалении.
    if servers::Entity::find_by_id(candidate.server_id)
        .lock(LockType::Update)
        .one(&transaction)
        .await?
        .is_none()
    {
        transaction.rollback().await?;
        tracing::debug!(%invite_id, %user_id, "server disappeared before invite acceptance");
        return Ok(AcceptInviteOutcome::NotFound);
    }
    let Some(invite) = server_invites::Entity::find_by_id(*invite_id)
        .filter(server_invites::Column::ServerId.eq(candidate.server_id))
        .filter(server_invites::Column::DeletedAt.is_null())
        .lock(LockType::Update)
        .one(&transaction)
        .await?
    else {
        transaction.rollback().await?;
        return Ok(AcceptInviteOutcome::NotFound);
    };
    if invite
        .expires_at
        .is_some_and(|expires_at| expires_at <= now)
    {
        transaction.rollback().await?;
        return Ok(AcceptInviteOutcome::Expired);
    }
    if invite.revoked_at.is_some() {
        transaction.rollback().await?;
        return Ok(AcceptInviteOutcome::Revoked);
    }
    if server_members::Entity::find()
        .filter(server_members::Column::ServerId.eq(invite.server_id))
        .filter(server_members::Column::UserId.eq(*user_id))
        .filter(server_members::Column::LeftAt.is_null())
        .one(&transaction)
        .await?
        .is_some()
    {
        transaction.rollback().await?;
        return Ok(AcceptInviteOutcome::AlreadyMember);
    }
    // Исключение и членство изменяются под той же блокировкой строки сервера.
    if let Some(exclusion) = server_member_exclusions::Entity::find()
        .filter(server_member_exclusions::Column::ServerId.eq(invite.server_id))
        .filter(server_member_exclusions::Column::UserId.eq(*user_id))
        .filter(server_member_exclusions::Column::ExpiresAt.gt(now))
        .order_by_desc(server_member_exclusions::Column::ExpiresAt)
        .one(&transaction)
        .await?
    {
        transaction.rollback().await?;
        return Ok(AcceptInviteOutcome::Excluded(exclusion.expires_at));
    }
    let uses = server_invite_uses::Entity::find()
        .filter(server_invite_uses::Column::InviteId.eq(*invite_id))
        .count(&transaction)
        .await?;
    if invite
        .max_uses
        .and_then(|max_uses| u64::try_from(max_uses).ok())
        .is_some_and(|max_uses| uses >= max_uses)
    {
        transaction.rollback().await?;
        return Ok(AcceptInviteOutcome::Exhausted);
    }

    server_members::ActiveModel {
        id: Set(Uuid::new_v4()),
        server_id: Set(invite.server_id),
        user_id: Set(*user_id),
        joined_at: Set(now),
        left_at: Set(None),
    }
    .insert(&transaction)
    .await?;
    server_invite_uses::ActiveModel {
        id: Set(Uuid::new_v4()),
        invite_id: Set(*invite_id),
        user_id: Set(*user_id),
        used_at: Set(now),
    }
    .insert(&transaction)
    .await?;
    transaction.commit().await?;

    Ok(AcceptInviteOutcome::Accepted)
}
