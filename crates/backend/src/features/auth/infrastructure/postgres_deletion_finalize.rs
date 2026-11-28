//! Окончательное обезличивание просроченных tombstone.
use super::entities::{
    oauth_accounts, oauth_handoffs, oauth_states, password_reset_tokens, sessions,
    user_nickname_history, user_password_change_trace, users,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, IntoActiveModel, QueryFilter,
    QuerySelect, Set, TransactionTrait, sea_query::LockType,
};

use uuid::Uuid;

/// Выбирает ожидающие финализации аккаунты на момент `now`.
pub(super) async fn expired_account_deletion_ids(
    db: &DatabaseConnection,
    now: DateTime<Utc>,
) -> anyhow::Result<Vec<Uuid>> {
    Ok(users::Entity::find()
        .select_only()
        .column(users::Column::Id)
        .filter(users::Column::Kind.eq("user"))
        .filter(users::Column::DeletionRequestedAt.is_not_null())
        .filter(users::Column::DeletionRestoreUntil.lte(now))
        .filter(users::Column::DeletionFinalizedAt.is_null())
        .into_tuple()
        .all(db)
        .await?)
}

/// Атомарно отзывает секрет восстановления; незавершённая очистка остаётся в очереди.
pub(super) async fn claim_account_finalization(
    db: &DatabaseConnection,
    user_id: &Uuid,
    now: DateTime<Utc>,
) -> anyhow::Result<bool> {
    let result = users::Entity::update_many()
        .col_expr(
            users::Column::DeletionTokenHash,
            sea_orm::sea_query::Expr::value(super::finalization_marker(user_id)),
        )
        .filter(users::Column::Id.eq(*user_id))
        .filter(users::Column::Kind.eq("user"))
        .filter(users::Column::DeletionRequestedAt.is_not_null())
        .filter(users::Column::DeletionRestoreUntil.lte(now))
        .filter(users::Column::DeletionFinalizedAt.is_null())
        .exec(db)
        .await?;
    if result.rows_affected == 1 {
        tracing::debug!(%user_id, "claimed account finalization");
    }
    Ok(result.rows_affected == 1)
}

/// Проверяет срок под блокировкой строки и обезличивает аккаунт в транзакции.
pub(super) async fn finalize_account_deletion(
    db: &DatabaseConnection,
    user_id: &Uuid,
    now: DateTime<Utc>,
) -> anyhow::Result<bool> {
    let tx = db.begin().await?;
    let Some(user) = users::Entity::find_by_id(*user_id)
        .filter(users::Column::Kind.eq("user"))
        .lock(LockType::Update)
        .one(&tx)
        .await?
    else {
        return Ok(false);
    };
    if user.deletion_requested_at.is_none()
        || user
            .deletion_restore_until
            .is_none_or(|deadline| deadline > now)
        || user.deletion_finalized_at.is_some()
    {
        return Ok(false);
    }
    let mut user = user.into_active_model();
    user.nickname = Set(format!(
        "deleted:{}",
        URL_SAFE_NO_PAD.encode(user_id.as_bytes())
    ));
    let anonymized_email = format!("deleted:{user_id}");
    user.email = Set(Some(anonymized_email.clone()));
    user.email_normalized = Set(Some(anonymized_email));
    user.password_hash = Set(None);
    user.avatar_image_id = Set(None);
    user.updated_at = Set(now);
    user.deletion_token_hash = Set(None);
    user.deletion_finalized_at = Set(Some(now));
    user.update(&tx).await?;
    oauth_accounts::Entity::delete_many()
        .filter(oauth_accounts::Column::UserId.eq(*user_id))
        .exec(&tx)
        .await?;
    oauth_handoffs::Entity::delete_many()
        .filter(oauth_handoffs::Column::UserId.eq(*user_id))
        .exec(&tx)
        .await?;
    oauth_states::Entity::delete_many()
        .filter(oauth_states::Column::UserId.eq(*user_id))
        .exec(&tx)
        .await?;
    password_reset_tokens::Entity::delete_many()
        .filter(password_reset_tokens::Column::UserId.eq(*user_id))
        .exec(&tx)
        .await?;
    user_nickname_history::Entity::delete_many()
        .filter(user_nickname_history::Column::UserId.eq(*user_id))
        .exec(&tx)
        .await?;
    user_password_change_trace::Entity::delete_many()
        .filter(user_password_change_trace::Column::UserId.eq(*user_id))
        .exec(&tx)
        .await?;
    sessions::Entity::delete_many()
        .filter(sessions::Column::UserId.eq(*user_id))
        .exec(&tx)
        .await?;
    crate::features::server_layout::infrastructure::delete_account_layout(&tx, *user_id).await?;
    tx.commit().await?;
    tracing::info!(%user_id, "expired account tombstone anonymized");
    Ok(true)
}
