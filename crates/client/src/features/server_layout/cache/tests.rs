use super::*;
use cheenhub_contracts::server_layout::{ServerRef, SidebarItem, SidebarLayout};

fn snapshot(revision: u64, ids: &[u128]) -> LayoutSnapshot {
    let instance_id = Uuid::from_u128(1);
    LayoutSnapshot {
        instance_id,
        generation: Uuid::from_u128(42),
        layout: SidebarLayout {
            revision,
            items: ids
                .iter()
                .map(|id| {
                    SidebarItem::Server(ServerRef {
                        instance_id,
                        server_id: Uuid::from_u128(*id),
                    })
                })
                .collect(),
        },
    }
}

fn catalog(ids: &[u128]) -> Vec<CachedServer> {
    ids.iter()
        .map(|id| CachedServer {
            id: Uuid::from_u128(*id).to_string(),
            name: format!("Сервер {id}"),
            avatar_url: None,
        })
        .collect()
}

fn record(revision: u64, ids: &[u128]) -> LayoutRecord {
    next_layout(
        None,
        &snapshot(revision, ids),
        LayoutObservation::default(),
        true,
    )
    .unwrap()
}

fn visible(preview: &Preview) -> Vec<String> {
    super::super::projection::project(
        preview.catalog.clone(),
        preview.snapshot.as_ref(),
        preview.include_unordered,
        |server| server.id.as_str(),
    )
    .into_iter()
    .map(|entry| match entry {
        super::super::projection::Entry::Server(server) => server.id,
        _ => unreachable!(),
    })
    .collect()
}

#[test]
fn delayed_layout_response_cannot_overwrite_newer_cached_revision() {
    let old = record(1, &[2, 3]);
    let observed = old.observation();
    let current = next_layout(Some(&old), &snapshot(2, &[3, 2]), observed, false).unwrap();

    assert!(next_layout(Some(&current), &old.snapshot, observed, true).is_err());
    assert!(next_layout(Some(&current), &old.snapshot, current.observation(), false).is_err());
}

#[test]
fn authoritative_rollback_changes_epoch_and_rejects_old_events() {
    let current = record(150, &[2, 3]);
    let restored = next_layout(
        Some(&current),
        &snapshot(100, &[2]),
        current.observation(),
        true,
    )
    .unwrap();

    assert_eq!(restored.snapshot.layout.revision, 100);
    assert_ne!(restored.epoch, current.epoch);
    assert!(
        next_layout(
            Some(&restored),
            &snapshot(151, &[2, 3]),
            current.observation(),
            false
        )
        .is_err()
    );
    assert!(
        next_layout(
            Some(&restored),
            &snapshot(101, &[2]),
            restored.observation(),
            false
        )
        .is_ok()
    );
}

#[test]
fn unchanged_snapshot_preserves_catalog_generation() {
    let current = record(1, &[2]);
    let same = next_layout(
        Some(&current),
        &current.snapshot,
        current.observation(),
        true,
    )
    .unwrap();

    assert_eq!(same.observation(), current.observation());
}

#[test]
fn newer_layout_hides_removed_server_from_offline_catalog() {
    let old = record(1, &[2, 3]);
    let catalog = CatalogRecord {
        catalog: catalog(&[2, 3]),
        observed_generation: old.generation,
        request_order: 1,
    };
    let current = next_layout(Some(&old), &snapshot(2, &[2]), old.observation(), false).unwrap();
    let preview = combine(Some(current), Some(catalog), Preview::default());

    assert!(!preview.include_unordered);
    assert_eq!(visible(&preview), vec![Uuid::from_u128(2).to_string()]);
}

#[test]
fn catalog_loaded_after_layout_keeps_newly_joined_server() {
    let current = record(1, &[2]);
    let catalog = CatalogRecord {
        catalog: catalog(&[2, 3]),
        observed_generation: current.generation,
        request_order: 1,
    };
    let preview = combine(Some(current), Some(catalog), Preview::default());

    assert!(preview.include_unordered);
    assert_eq!(
        visible(&preview),
        vec![
            Uuid::from_u128(2).to_string(),
            Uuid::from_u128(3).to_string()
        ]
    );
}

#[test]
fn older_catalog_is_not_revalidated_after_layout_rollback() {
    let first = record(1, &[2]);
    let catalog = CatalogRecord {
        catalog: catalog(&[2, 3]),
        observed_generation: first.generation,
        request_order: 1,
    };
    let current = next_layout(
        Some(&first),
        &snapshot(2, &[2, 3]),
        first.observation(),
        false,
    )
    .unwrap();
    let restored =
        next_layout(Some(&current), &first.snapshot, current.observation(), true).unwrap();
    let preview = combine(Some(restored), Some(catalog), Preview::default());

    assert!(!preview.include_unordered);
    assert_eq!(visible(&preview), vec![Uuid::from_u128(2).to_string()]);
}

#[test]
fn superseded_catalog_request_cannot_replace_newer_catalog() {
    assert!(!catalog_is_current(2, 1));
    assert!(!catalog_is_current(2, 2));
    assert!(catalog_is_current(2, 3));
}

#[test]
fn later_failed_catalog_request_does_not_discard_earlier_success() {
    let last_saved = 1;
    let successful = 2;
    let _later_failed = 3;

    assert!(catalog_is_current(last_saved, successful));
    assert!(!catalog_is_current(successful, last_saved));
    assert!(catalog_is_current(0, successful));
}

#[test]
fn legacy_catalog_remains_available_but_loses_unordered_entries_after_layout_update() {
    let old = record(1, &[2]);
    let legacy = Preview {
        snapshot: Some(old.snapshot.clone()),
        catalog: catalog(&[2, 3]),
        include_unordered: true,
        layout_generation: old.generation,
    };
    let unchanged = combine(Some(old.clone()), None, legacy.clone());
    let current = next_layout(Some(&old), &snapshot(2, &[2]), old.observation(), false).unwrap();
    let updated = combine(Some(current), None, legacy);

    assert!(unchanged.include_unordered);
    assert!(!updated.include_unordered);
    assert_eq!(visible(&updated), vec![Uuid::from_u128(2).to_string()]);
}

#[test]
fn epoch_conflict_requires_authoritative_reload_even_for_newer_event() {
    let before = record(150, &[2, 3]);
    let restored = next_layout(
        Some(&before),
        &snapshot(100, &[2]),
        before.observation(),
        true,
    )
    .unwrap();
    let rejection = next_layout(
        Some(&restored),
        &snapshot(151, &[2, 3]),
        before.observation(),
        false,
    )
    .err()
    .unwrap();
    assert_eq!(rejection, SaveRejection::EpochChanged);
    assert!(!before.observation().same_epoch(restored.observation()));

    let reloaded = next_layout(
        Some(&restored),
        &snapshot(100, &[2]),
        restored.observation(),
        true,
    )
    .unwrap();
    assert!(
        next_layout(
            Some(&reloaded),
            &snapshot(101, &[2]),
            reloaded.observation(),
            false
        )
        .is_ok()
    );
}

#[test]
fn stale_same_epoch_snapshot_is_rejected() {
    let before = record(10, &[2, 3]);
    let newer = next_layout(
        Some(&before),
        &snapshot(11, &[3, 2]),
        before.observation(),
        false,
    )
    .unwrap();
    let rejection = next_layout(Some(&newer), &before.snapshot, before.observation(), true)
        .err()
        .unwrap();
    assert_eq!(rejection, SaveRejection::Stale);
    assert!(next_layout(Some(&newer), &before.snapshot, before.observation(), false).is_err());
}

#[test]
fn previous_backend_generation_cannot_replace_newer_authoritative_generation() {
    let previous = record(150, &[2, 3]);
    let mut restored = snapshot(100, &[2]);
    restored.generation = Uuid::from_u128(43);
    let current = next_layout(Some(&previous), &restored, previous.observation(), true).unwrap();

    assert!(
        next_layout(
            Some(&current),
            &previous.snapshot,
            current.observation(),
            false
        )
        .is_err()
    );
    assert_ne!(current.epoch, previous.epoch);
}
