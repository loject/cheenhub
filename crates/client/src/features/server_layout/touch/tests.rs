use super::*;

#[test]
fn delayed_hit_is_rejected_even_when_pointer_returns_to_same_coordinates() {
    let sample = Gesture {
        id: 1,
        source: MenuEntity::Folder(Uuid::from_u128(1)),
        origin: (0.0, 0.0),
        point: (10.0, 20.0),
        started: Instant::now(),
        phase: Phase::Drag,
        position_epoch: 3,
    };
    let returned = Gesture {
        position_epoch: 5,
        ..sample
    };
    let released = Gesture {
        phase: Phase::Press,
        ..sample
    };

    assert!(sample.matches_drag_sample(sample));
    assert!(!returned.matches_drag_sample(sample));
    assert!(!released.matches_drag_sample(sample));
}

#[test]
fn movement_before_hold_is_scroll_and_cannot_turn_into_drag() {
    assert_eq!(next_phase(Phase::Press, 399, 9.0), Phase::Scroll);
    assert_eq!(next_phase(Phase::Scroll, 800, 50.0), Phase::Scroll);
}

#[test]
fn stationary_hold_requires_movement_to_start_drag() {
    assert_eq!(next_phase(Phase::Press, 400, 7.9), Phase::Press);
    assert_eq!(next_phase(Phase::Press, 400, 8.0), Phase::Drag);
    assert_eq!(next_phase(Phase::Drag, 900, 0.0), Phase::Drag);
}

#[test]
fn short_swipe_preserves_first_and_final_displacement_without_runtime_poll() {
    let first = scroll_delta(Phase::Press, 100.0, 98.0, 90.0);
    let final_delta = scroll_delta(Phase::Scroll, 100.0, 90.0, 75.0);

    assert_eq!(first, 10.0);
    assert_eq!(final_delta, 15.0);
    assert_eq!(first + final_delta, 25.0);
}

#[test]
fn scroll_reversal_preserves_signed_displacement() {
    assert_eq!(scroll_delta(Phase::Scroll, 100.0, 80.0, 95.0), -15.0);
}

#[test]
fn delayed_drop_cannot_finish_a_new_drag_of_the_same_entity() {
    let source = MenuEntity::Folder(Uuid::from_u128(1));
    assert!(is_current_drag(source, 7, Some(source), 7));
    assert!(!is_current_drag(source, 7, Some(source), 8));
    assert!(!is_current_drag(source, 7, None, 7));
    assert!(!is_current_drag(
        source,
        7,
        Some(MenuEntity::Folder(Uuid::from_u128(2))),
        7
    ));
}
