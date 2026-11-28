//! Постоянный кеш подтверждённой раскладки и каталога серверов.

use super::catalog_cache::CachedServer;
use cheenhub_contracts::server_layout::LayoutSnapshot;
use dioxus_sdk_storage::{LocalStorage, StorageBacking};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

mod platform;

/// Согласованное локальное представление данных для просмотра без сети.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Preview {
    /// Последний подтверждённый снимок порядка серверов.
    pub(super) snapshot: Option<LayoutSnapshot>,
    /// Метаданные последнего сохранённого каталога.
    pub(super) catalog: Vec<CachedServer>,
    /// Можно ли отображать серверы каталога вне подтверждённого порядка.
    pub(super) include_unordered: bool,
    layout_generation: Option<Uuid>,
}

/// Поколение записи и эпоха, изменяемая при авторитетном сбросе ревизии.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LayoutObservation {
    generation: Option<Uuid>,
    epoch: Option<Uuid>,
}

#[derive(Clone, Serialize, Deserialize)]
struct LayoutRecord {
    snapshot: LayoutSnapshot,
    generation: Option<Uuid>,
    epoch: Option<Uuid>,
}

impl LayoutRecord {
    fn observation(&self) -> LayoutObservation {
        LayoutObservation {
            generation: self.generation,
            epoch: self.epoch,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct CatalogRecord {
    catalog: Vec<CachedServer>,
    observed_generation: Option<Uuid>,
    #[serde(default)]
    request_order: u64,
}

impl LayoutObservation {
    /// Проверяет принадлежность наблюдений одной эпохе кеша.
    pub(super) fn same_epoch(self, other: Self) -> bool {
        self.epoch == other.epoch
    }
}

/// Причина отклонения записи подтверждённого снимка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SaveRejection {
    /// Другая вкладка уже сменила эпоху кеша.
    EpochChanged,
    /// В кеше есть более актуальная запись той же эпохи.
    Stale,
}

fn next_layout(
    current: Option<&LayoutRecord>,
    snapshot: &LayoutSnapshot,
    observed: LayoutObservation,
    authoritative: bool,
) -> Result<LayoutRecord, SaveRejection> {
    let previous = current.map(LayoutRecord::observation).unwrap_or_default();
    if !previous.same_epoch(observed) {
        return Err(SaveRejection::EpochChanged);
    }
    if let Some(current) = current {
        if current.snapshot == *snapshot {
            return Ok(current.clone());
        }
        let reset = current.snapshot.instance_id != snapshot.instance_id
            || current.snapshot.generation != snapshot.generation
            || snapshot.layout.revision <= current.snapshot.layout.revision;
        if reset && (!authoritative || previous.generation != observed.generation) {
            return Err(SaveRejection::Stale);
        }
        return Ok(LayoutRecord {
            snapshot: snapshot.clone(),
            generation: Some(Uuid::new_v4()),
            epoch: if reset {
                Some(Uuid::new_v4())
            } else {
                previous.epoch
            },
        });
    }
    Ok(LayoutRecord {
        snapshot: snapshot.clone(),
        generation: Some(Uuid::new_v4()),
        epoch: None,
    })
}

fn key(user_id: Uuid, version: &str) -> String {
    let backend = crate::config::api_url("/server-layout").expect("valid backend URL");
    let digest = hex::encode(Sha256::digest(backend.as_str().as_bytes()));
    format!("cheenhub.server-layout.{version}.{digest}.{user_id}")
}

fn read_record<T: serde::de::DeserializeOwned + Clone + 'static>(
    user_id: Uuid,
    version: &str,
) -> Option<T> {
    LocalStorage::get(&key(user_id, version)).or_else(|| {
        let backend = crate::config::api_url("/server-layout").ok()?;
        LocalStorage::get(&format!(
            "cheenhub.server-layout.{version}:{backend}:{user_id}"
        ))
    })
}

fn persist<T: Serialize>(key: String, value: &T) -> bool {
    if let Err(error) = LocalStorage::try_set(key, value) {
        dioxus::prelude::warn!(%error, "could not persist optional server layout cache");
        return false;
    }
    true
}

fn legacy_preview(user_id: Uuid) -> Preview {
    read_record::<Preview>(user_id, "v2").unwrap_or_else(|| Preview {
        snapshot: read_record::<LayoutSnapshot>(user_id, "v1"),
        catalog: super::catalog_cache::load_legacy(user_id),
        ..Preview::default()
    })
}

fn load_layout(user_id: Uuid) -> Option<LayoutRecord> {
    read_record(user_id, "layout.v3").or_else(|| {
        let legacy = legacy_preview(user_id);
        Some(LayoutRecord {
            snapshot: legacy.snapshot?,
            generation: legacy.layout_generation,
            epoch: None,
        })
    })
}

fn combine(
    layout: Option<LayoutRecord>,
    catalog: Option<CatalogRecord>,
    legacy: Preview,
) -> Preview {
    let generation = layout.as_ref().and_then(|record| record.generation);
    let (catalog, include_unordered) = match catalog {
        Some(record) => (record.catalog, record.observed_generation == generation),
        None => (
            legacy.catalog,
            legacy.include_unordered && legacy.layout_generation == generation,
        ),
    };
    Preview {
        snapshot: layout.map(|record| record.snapshot),
        catalog,
        include_unordered,
        layout_generation: generation,
    }
}

/// Загружает независимые записи; прежний формат используется до первой новой записи.
fn load_preview(user_id: Uuid) -> Preview {
    combine(
        load_layout(user_id),
        read_record(user_id, "catalog.v3"),
        legacy_preview(user_id),
    )
}

/// Загружает офлайн-представление вне UI-потока на нативных платформах.
pub(super) async fn load_preview_async(user_id: Uuid) -> Option<Preview> {
    match platform::read(move || load_preview(user_id)).await {
        Ok(preview) => Some(preview),
        Err(error) => {
            dioxus::prelude::warn!(%error, %user_id, "could not load offline server preview");
            None
        }
    }
}

/// Читает снимок и его эпоху из одной записи вне UI-потока на native.
pub(super) async fn read_layout(
    user_id: Uuid,
) -> Option<(LayoutObservation, Option<LayoutSnapshot>)> {
    match platform::read(move || {
        let record = load_layout(user_id);
        let observation = record
            .as_ref()
            .map(LayoutRecord::observation)
            .unwrap_or_default();
        (observation, record.map(|record| record.snapshot))
    })
    .await
    {
        Ok(result) => Some(result),
        Err(error) => {
            dioxus::prelude::warn!(%error, %user_id, "could not read server layout cache");
            None
        }
    }
}

fn observe(user_id: Uuid) -> LayoutObservation {
    load_layout(user_id)
        .as_ref()
        .map(LayoutRecord::observation)
        .unwrap_or_default()
}

/// Сохраняет подтверждённую раскладку, отклоняя устаревшие ответы и события предыдущей эпохи.
pub(super) async fn save(
    user_id: Uuid,
    snapshot: &LayoutSnapshot,
    observed: LayoutObservation,
    authoritative: bool,
) -> Result<LayoutObservation, SaveRejection> {
    let snapshot = snapshot.clone();
    match platform::with_lock(&key(user_id, "transaction.v4"), move || {
        save_locked(user_id, &snapshot, observed, authoritative)
    })
    .await
    {
        Ok(result) => result,
        Err(error) => {
            dioxus::prelude::warn!(%error, %user_id, "offline layout cache transaction unavailable");
            Ok(observed)
        }
    }
}

fn save_locked(
    user_id: Uuid,
    snapshot: &LayoutSnapshot,
    observed: LayoutObservation,
    authoritative: bool,
) -> Result<LayoutObservation, SaveRejection> {
    let current = load_layout(user_id);
    let next =
        next_layout(current.as_ref(), snapshot, observed, authoritative).inspect_err(|reason| {
            dioxus::prelude::debug!(
                %user_id, revision = snapshot.layout.revision, ?reason,
                "discarded offline server layout"
            );
        })?;
    if current
        .as_ref()
        .is_none_or(|current| current.snapshot != next.snapshot)
    {
        if !persist(key(user_id, "layout.v3"), &next) {
            return Ok(observed);
        }
        dioxus::prelude::debug!(
            revision = snapshot.layout.revision,
            "updated offline server layout generation"
        );
    }
    Ok(next.observation())
}

/// Резервирует порядковый номер запроса под межпроцессной блокировкой.
/// Отменённый запрос не мешает сохранению более раннего успешного ответа.
pub(super) async fn begin_catalog(user_id: Uuid) -> (Option<Uuid>, Option<u64>) {
    match platform::with_lock(&key(user_id, "transaction.v4"), move || {
        let generation = observe(user_id).generation;
        let issued = read_record::<u64>(user_id, "catalog-sequence.v4").unwrap_or_default();
        let saved = read_record::<CatalogRecord>(user_id, "catalog.v3")
            .map_or(0, |record| record.request_order);
        let order = issued
            .max(saved)
            .checked_add(1)
            .filter(|order| persist(key(user_id, "catalog-sequence.v4"), order));
        (generation, order)
    })
    .await
    {
        Ok(observation) => observation,
        Err(error) => {
            dioxus::prelude::warn!(%error, %user_id, "offline catalog transaction unavailable");
            (None, None)
        }
    }
}

fn catalog_is_current(latest_saved: u64, request_order: u64) -> bool {
    request_order > latest_saved
}

/// Сохраняет успешный ответ, если более поздний запрос ещё не был сохранён.
pub(super) async fn save_catalog(
    user_id: Uuid,
    catalog: Vec<CachedServer>,
    observed_generation: Option<Uuid>,
    request_order: Option<u64>,
) {
    let Some(request_order) = request_order else {
        return;
    };
    if let Err(error) = platform::with_lock(&key(user_id, "transaction.v4"), move || {
        save_catalog_locked(user_id, catalog, observed_generation, request_order)
    })
    .await
    {
        dioxus::prelude::warn!(%error, %user_id, "offline catalog transaction unavailable");
    }
}

fn save_catalog_locked(
    user_id: Uuid,
    catalog: Vec<CachedServer>,
    observed_generation: Option<Uuid>,
    request_order: u64,
) {
    let latest_saved = read_record::<CatalogRecord>(user_id, "catalog.v3")
        .map_or(0, |record| record.request_order);
    if !catalog_is_current(latest_saved, request_order) {
        dioxus::prelude::debug!(%user_id, request_order, latest_saved, "discarded superseded offline server catalog");
        return;
    }
    let record = CatalogRecord {
        catalog,
        observed_generation,
        request_order,
    };
    if !persist(key(user_id, "catalog.v3"), &record) {
        return;
    }
    dioxus::prelude::debug!(%user_id, server_count = record.catalog.len(), "saved coordinated server catalog preview");
}

#[cfg(test)]
mod tests;
