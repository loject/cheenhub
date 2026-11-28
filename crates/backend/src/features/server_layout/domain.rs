//! Правила согласования конфигурации и обработки ревизий.

use cheenhub_contracts::server_layout::{
    LayoutOperation, LayoutOperationRequest, LayoutOperationStatus, SidebarLayout,
};
use uuid::Uuid;

fn advance(layout: &mut SidebarLayout) -> anyhow::Result<()> {
    let next = layout
        .revision
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("layout revision overflow"))?;
    anyhow::ensure!(
        i64::try_from(next).is_ok(),
        "layout revision exceeds storage range"
    );
    layout.revision = next;
    Ok(())
}

/// Согласует подтверждённое членство и применяет операцию при совпадении ревизии.
///
/// Повтор ранее сохранённой операции распознаётся даже при устаревшей ревизии.
/// Изменение состава серверов также создаёт новую ревизию.
///
/// # Errors
/// Ошибка при исчерпании диапазона ревизий.
pub(super) fn process(
    layout: &mut SidebarLayout,
    instance_id: Uuid,
    generation: Uuid,
    server_ids: &[Uuid],
    request: Option<&LayoutOperationRequest>,
    receipt: Option<&LayoutOperation>,
) -> anyhow::Result<Option<LayoutOperationStatus>> {
    if layout.reconcile_instance(instance_id, server_ids) {
        advance(layout)?;
    }
    let Some(request) = request else {
        return Ok(None);
    };
    let status = if let Some(receipt) = receipt {
        if receipt == &request.operation {
            LayoutOperationStatus::AlreadyApplied
        } else {
            LayoutOperationStatus::Invalid
        }
    } else if request.expected_generation != generation {
        tracing::debug!(operation_id = %request.operation_id, %generation, expected_generation = %request.expected_generation, "rejected server layout operation from previous backend generation");
        LayoutOperationStatus::Conflict
    } else if request.expected_revision != layout.revision {
        LayoutOperationStatus::Conflict
    } else {
        match layout.apply(&request.operation) {
            Ok(changed) => {
                if changed {
                    advance(layout)?;
                }
                LayoutOperationStatus::Applied
            }
            Err(error) => {
                tracing::debug!(operation_id = %request.operation_id, ?error, "rejected invalid server layout operation");
                LayoutOperationStatus::Invalid
            }
        }
    };
    Ok(Some(status))
}

#[cfg(test)]
mod tests;
