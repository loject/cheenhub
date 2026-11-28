//! Конкретное хранилище персональных конфигураций.

use cheenhub_contracts::server_layout::{
    LayoutOperation, LayoutOperationRequest, LayoutOperationStatus, LayoutSnapshot, SidebarLayout,
};
use chrono::{DateTime, Duration, Utc};
use sea_orm::DatabaseConnection;
use std::collections::HashMap;
use tokio::sync::Mutex;
use uuid::Uuid;

use super::domain;
mod entities;
mod postgres;

const RECEIPT_RETENTION: Duration = Duration::days(7);

/// Хранилище PostgreSQL или локальная реализация для тестов и разработки.
pub(crate) struct LayoutStore {
    instance_id: Uuid,
    generation: Uuid,
    storage: Storage,
}

enum Storage {
    Postgres(DatabaseConnection),
    Memory(Mutex<HashMap<Uuid, MemoryEntry>>),
}

#[derive(Default)]
struct MemoryEntry {
    layout: SidebarLayout,
    receipts: HashMap<Uuid, LayoutOperation>,
}

impl Default for LayoutStore {
    fn default() -> Self {
        Self {
            instance_id: Uuid::new_v4(),
            generation: Uuid::new_v4(),
            storage: Storage::Memory(Mutex::new(HashMap::new())),
        }
    }
}

impl LayoutStore {
    /// Открывает постоянное хранилище и загружает идентичность экземпляра.
    ///
    /// # Errors
    /// База недоступна или миграции не применены.
    pub(crate) async fn postgres(database: DatabaseConnection) -> anyhow::Result<Self> {
        let instance_id = postgres::instance_id(&database).await?;
        let generation = Uuid::new_v4();
        tracing::info!(%instance_id, %generation, "server layout instance initialized");
        Ok(Self {
            instance_id,
            generation,
            storage: Storage::Postgres(database),
        })
    }

    /// Атомарно согласует и при необходимости изменяет конфигурацию пользователя.
    ///
    /// Каталог должен быть подтверждённым. Вызывающая сторона удерживает блокировку
    /// жизненного цикла аккаунта на протяжении чтения каталога и записи.
    ///
    /// # Errors
    /// Ошибка хранилища или исчерпание ревизий.
    pub(super) async fn process(
        &self,
        user_id: Uuid,
        server_ids: &[Uuid],
        request: Option<&LayoutOperationRequest>,
        admission: &super::admission::LayoutAdmission,
    ) -> anyhow::Result<(LayoutSnapshot, Option<LayoutOperationStatus>, bool)> {
        let (layout, status, changed) = match &self.storage {
            Storage::Postgres(database) => {
                postgres::process(
                    database,
                    self.instance_id,
                    self.generation,
                    user_id,
                    server_ids,
                    request,
                    admission,
                )
                .await?
            }
            Storage::Memory(entries) => {
                let mut entries = entries.lock().await;
                let entry = entries.entry(user_id).or_default();
                let mut next = entry.layout.clone();
                let receipt = request.and_then(|request| entry.receipts.get(&request.operation_id));
                if request.is_some() && receipt.is_none() {
                    admission.try_mutation(user_id)?;
                }
                let status = domain::process(
                    &mut next,
                    self.instance_id,
                    self.generation,
                    server_ids,
                    request,
                    receipt,
                )?;
                if let Some(request) =
                    request.filter(|_| status == Some(LayoutOperationStatus::Applied))
                {
                    entry
                        .receipts
                        .insert(request.operation_id, request.operation.clone());
                }
                let changed = entry.layout.revision != next.revision;
                entry.layout = next.clone();
                (next, status, changed)
            }
        };
        Ok((
            LayoutSnapshot {
                instance_id: self.instance_id,
                generation: self.generation,
                layout,
            },
            status,
            changed,
        ))
    }

    /// Удаляет просроченные подтверждения операций всех пользователей PostgreSQL.
    /// Локальное тестовое хранилище не требует фоновой очистки.
    ///
    /// # Errors
    /// Ошибка удаления записей из базы данных.
    pub(super) async fn cleanup_expired_receipts(&self, now: DateTime<Utc>) -> anyhow::Result<u64> {
        match &self.storage {
            Storage::Postgres(database) => {
                postgres::cleanup_expired_receipts(database, now - RECEIPT_RETENTION).await
            }
            Storage::Memory(_) => Ok(0),
        }
    }

    /// Удаляет конфигурацию обезличенного аккаунта из локального тестового хранилища.
    pub(crate) async fn forget_memory_account(&self, user_id: Uuid) {
        if let Storage::Memory(entries) = &self.storage {
            entries.lock().await.remove(&user_id);
        }
    }
}

/// Удаляет конфигурацию и историю операций в транзакции удаления аккаунта.
///
/// # Errors
/// Не удалось удалить запись в базе данных.
pub(crate) async fn delete_account_layout(
    database: &impl sea_orm::ConnectionTrait,
    user_id: Uuid,
) -> anyhow::Result<()> {
    use sea_orm::EntityTrait;
    entities::layout::Entity::delete_by_id(user_id)
        .exec(database)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
