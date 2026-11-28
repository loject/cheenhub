use super::*;
use std::time::Duration;

#[test]
fn newer_catalog_can_display_servers_missing_from_layout() {
    let changed_at = Instant::now();
    let observation = CatalogObservation {
        started_at: changed_at + Duration::from_secs(1),
        layout_generation: None,
        request_order: Some(1),
    };

    assert!(observation.allows_unordered(Some(changed_at)));
    assert!(observation.allows_unordered(None));
}

#[test]
fn catalog_started_before_layout_change_cannot_restore_removed_servers() {
    let started_at = Instant::now();
    let observation = CatalogObservation {
        started_at,
        layout_generation: None,
        request_order: Some(1),
    };

    assert!(!observation.allows_unordered(Some(started_at + Duration::from_secs(1))));
    assert!(!observation.allows_unordered(Some(started_at)));
}
