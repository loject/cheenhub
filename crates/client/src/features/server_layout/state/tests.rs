use super::*;
use cheenhub_contracts::server_layout::SidebarLayout;

fn snapshot(instance: u128, revision: u64) -> LayoutSnapshot {
    LayoutSnapshot {
        instance_id: Uuid::from_u128(instance),
        generation: Uuid::from_u128(42),
        layout: SidebarLayout {
            revision,
            items: Vec::new(),
        },
    }
}

#[test]
fn full_load_accepts_rolled_back_revision() {
    let cached = snapshot(1, 150);
    let restored = snapshot(1, 100);

    assert!(!is_newer(&cached, &restored));
    assert_eq!(merge_loaded(restored.clone(), None), restored);
}

#[test]
fn full_load_preserves_only_newer_event_from_loaded_instance() {
    let loaded = snapshot(1, 100);

    assert_eq!(merge_loaded(loaded.clone(), Some(snapshot(1, 99))), loaded);
    assert_eq!(merge_loaded(loaded.clone(), Some(snapshot(2, 200))), loaded);
    assert_eq!(
        merge_loaded(loaded, Some(snapshot(1, 101))),
        snapshot(1, 101)
    );
}

#[test]
fn committed_response_during_resynchronization_requests_reload_without_failure() {
    for status in [
        LayoutOperationStatus::Applied,
        LayoutOperationStatus::AlreadyApplied,
    ] {
        assert_eq!(
            response_disposition(&status, false),
            ResponseDisposition::ConfirmedReload
        );
        assert_eq!(
            response_disposition(&status, true),
            ResponseDisposition::UseSnapshot
        );
    }
}

#[test]
fn uncommitted_response_during_resynchronization_is_not_reported_as_success() {
    for status in [
        LayoutOperationStatus::Conflict,
        LayoutOperationStatus::Invalid,
    ] {
        assert_eq!(
            response_disposition(&status, false),
            ResponseDisposition::UnconfirmedReload
        );
        assert_eq!(
            response_disposition(&status, true),
            ResponseDisposition::UseSnapshot
        );
    }
}

#[test]
fn load_retry_delay_grows_and_stays_bounded() {
    let mut delay = INITIAL_LOAD_RETRY_MS;
    let mut actual = Vec::new();
    for _ in 0..7 {
        actual.push(delay);
        delay = next_load_retry_delay(delay);
    }

    assert_eq!(actual, vec![1000, 2000, 4000, 8000, 15000, 15000, 15000]);
}

#[test]
fn full_load_ignores_higher_revision_from_previous_backend_generation() {
    let mut restored = snapshot(1, 100);
    restored.generation = Uuid::from_u128(43);
    let previous = snapshot(1, 150);

    assert!(!same_generation(&restored, &previous));
    assert_eq!(merge_loaded(restored.clone(), Some(previous)), restored);
}
