use super::*;

#[test]
fn scroll_direction_and_speed_follow_distance_to_viewport_edge() {
    assert_eq!(scroll_step(100.0, 100.0, 200.0), -MAX_STEP_PX);
    assert_eq!(scroll_step(118.0, 100.0, 200.0), -MAX_STEP_PX / 2.0);
    assert_eq!(scroll_step(200.0, 100.0, 200.0), 0.0);
    assert_eq!(scroll_step(282.0, 100.0, 200.0), MAX_STEP_PX / 2.0);
    assert_eq!(scroll_step(300.0, 100.0, 200.0), MAX_STEP_PX);
}

#[test]
fn fresh_pointer_from_previous_drag_is_rejected() {
    let sample = ScrollPointer::new(100.0, 7);
    let now = sample.updated;

    assert!(sample.is_current(7, now));
    assert!(!sample.is_current(8, now));
}

#[test]
fn pointer_expires_even_with_matching_drag_generation() {
    let sample = ScrollPointer::new(100.0, 7);
    let timeout = std::time::Duration::from_millis(POINTER_TIMEOUT_MS as u64);

    assert!(sample.is_current(7, sample.updated + timeout));
    assert!(!sample.is_current(
        7,
        sample.updated + timeout + std::time::Duration::from_millis(1)
    ));
}

#[test]
fn pointer_outside_viewport_or_empty_viewport_does_not_scroll() {
    assert_eq!(scroll_step(99.0, 100.0, 200.0), 0.0);
    assert_eq!(scroll_step(301.0, 100.0, 200.0), 0.0);
    assert_eq!(scroll_step(100.0, 100.0, 0.0), 0.0);
}

#[test]
fn changed_pointer_cannot_apply_previous_scroll_measurement() {
    let measured = ScrollPointer::new(100.0, 7);
    let now = measured.updated + std::time::Duration::from_millis(32);
    let moved = ScrollPointer {
        y: 300.0,
        updated: now,
        ..measured
    };
    let stationary = ScrollPointer {
        updated: now,
        ..measured
    };

    assert!(!moved.matches_sample(measured, 7, now));
    assert!(stationary.matches_sample(measured, 7, now));
    assert!(!stationary.matches_sample(measured, 8, now));
}
