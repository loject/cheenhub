//! Метаданные офлайн-каталога и отметки начала подтверждённых сетевых загрузок.

use cheenhub_contracts::rest::ServerSummary;
use dioxus_sdk_storage::{LocalStorage, StorageBacking};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use web_time::Instant;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CachedServer {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) avatar_url: Option<String>,
}

/// Отметка начала запроса каталога до получения ответа.
/// Позволяет отличить свежий каталог от ответа, начатого до изменения раскладки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CatalogObservation {
    started_at: Instant,
    layout_generation: Option<Uuid>,
    request_order: Option<u64>,
}

impl CatalogObservation {
    /// Разрешает отображение дополнительных серверов, если каталог заведомо свежее снимка.
    pub(super) fn allows_unordered(self, layout_changed_at: Option<Instant>) -> bool {
        layout_changed_at.is_none_or(|changed_at| self.started_at > changed_at)
    }
}

/// Фиксирует начало загрузки относительно последней сохранённой раскладки аккаунта.
pub(crate) async fn begin_catalog_load(user_id: &str) -> CatalogObservation {
    let started_at = Instant::now();
    let (layout_generation, request_order) = match Uuid::parse_str(user_id) {
        Ok(user_id) => super::cache::begin_catalog(user_id).await,
        Err(_) => (None, None),
    };
    CatalogObservation {
        started_at,
        layout_generation,
        request_order,
    }
}

/// Сохраняет метаданные только успешно загруженного каталога вместе с раскладкой.
/// Роли, разрешения и токены не кешируются.
pub(crate) async fn save_catalog(
    user_id: &str,
    servers: &[ServerSummary],
    observation: CatalogObservation,
) {
    let Ok(user_id) = Uuid::parse_str(user_id) else {
        return;
    };
    let catalog = servers
        .iter()
        .map(|server| CachedServer {
            id: server.id.clone(),
            name: server.name.clone(),
            avatar_url: server.avatar_url.clone(),
        })
        .collect();
    super::cache::save_catalog(
        user_id,
        catalog,
        observation.layout_generation,
        observation.request_order,
    )
    .await;
}

/// Читает прежний формат при переходе на единый кеш.
pub(super) fn load_legacy(user_id: Uuid) -> Vec<CachedServer> {
    let backend = crate::config::api_url("/server-layout").expect("valid backend URL");
    let key = format!("cheenhub.server-layout.catalog.v1:{backend}:{user_id}");
    LocalStorage::get::<Vec<CachedServer>>(&key).unwrap_or_default()
}

#[cfg(test)]
mod tests;
