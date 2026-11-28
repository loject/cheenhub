//! Транзакционное сохранение конфигурации и подтверждённых UUID операций.

use super::RECEIPT_RETENTION;
use super::entities::{instance, layout, receipt};
use crate::features::server_layout::domain;
use cheenhub_contracts::server_layout::{
    LayoutOperation, LayoutOperationRequest, LayoutOperationStatus, SidebarLayout,
};
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, IntoActiveModel, QueryFilter,
    QuerySelect, Set, TransactionTrait, sea_query::OnConflict,
};
use uuid::Uuid;

pub(super) async fn instance_id(database: &DatabaseConnection) -> anyhow::Result<Uuid> {
    const SLOT: i32 = 1;
    instance::Entity::insert(instance::ActiveModel {
        slot: Set(SLOT),
        id: Set(Uuid::new_v4()),
    })
    .on_conflict(
        OnConflict::column(instance::Column::Slot)
            .do_nothing()
            .to_owned(),
    )
    .exec_without_returning(database)
    .await?;
    Ok(instance::Entity::find_by_id(SLOT)
        .one(database)
        .await?
        .ok_or_else(|| anyhow::anyhow!("missing server layout instance"))?
        .id)
}

pub(super) async fn process(
    database: &DatabaseConnection,
    instance_id: Uuid,
    generation: Uuid,
    user_id: Uuid,
    server_ids: &[Uuid],
    request: Option<&LayoutOperationRequest>,
    admission: &super::super::admission::LayoutAdmission,
) -> anyhow::Result<(SidebarLayout, Option<LayoutOperationStatus>, bool)> {
    let transaction = database.begin().await?;
    layout::Entity::insert(layout::ActiveModel {
        user_id: Set(user_id),
        revision: Set(0),
        items: Set(serde_json::json!([])),
    })
    .on_conflict(
        OnConflict::column(layout::Column::UserId)
            .do_nothing()
            .to_owned(),
    )
    .exec_without_returning(&transaction)
    .await?;
    let row = layout::Entity::find_by_id(user_id)
        .lock_exclusive()
        .one(&transaction)
        .await?
        .ok_or_else(|| anyhow::anyhow!("missing user server layout"))?;
    let mut current = SidebarLayout {
        revision: u64::try_from(row.revision)?,
        items: serde_json::from_value(row.items.clone())?,
    };
    let previous_revision = current.revision;
    let now = Utc::now();
    let saved = if let Some(request) = request {
        receipt::Entity::delete_many()
            .filter(receipt::Column::UserId.eq(user_id))
            .filter(receipt::Column::AppliedAt.lt(now - RECEIPT_RETENTION))
            .exec(&transaction)
            .await?;
        receipt::Entity::find_by_id((user_id, request.operation_id))
            .one(&transaction)
            .await?
            .map(|row| serde_json::from_value::<LayoutOperation>(row.payload))
            .transpose()?
    } else {
        None
    };
    if request.is_some() && saved.is_none() {
        admission.try_mutation(user_id)?;
    }
    let status = domain::process(
        &mut current,
        instance_id,
        generation,
        server_ids,
        request,
        saved.as_ref(),
    )?;
    let changed = previous_revision != current.revision;
    if changed {
        let mut row = row.into_active_model();
        row.revision = Set(i64::try_from(current.revision)?);
        row.items = Set(serde_json::to_value(&current.items)?);
        row.update(&transaction).await?;
    }
    if let Some(request) = request.filter(|_| status == Some(LayoutOperationStatus::Applied)) {
        receipt::ActiveModel {
            user_id: Set(user_id),
            operation_id: Set(request.operation_id),
            payload: Set(serde_json::to_value(&request.operation)?),
            applied_at: Set(now),
        }
        .insert(&transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok((current, status, changed))
}

/// Удаляет подтверждения старше cutoff независимо от активности пользователя.
pub(super) async fn cleanup_expired_receipts(
    database: &DatabaseConnection,
    cutoff: DateTime<Utc>,
) -> anyhow::Result<u64> {
    Ok(receipt::Entity::delete_many()
        .filter(receipt::Column::AppliedAt.lt(cutoff))
        .exec(database)
        .await?
        .rows_affected)
}
