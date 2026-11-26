use super::*;

#[test]
fn cancellation_releases_current_and_late_resources_once() {
    let control = MicrophoneStartControl::default();
    let released = Rc::new(Cell::new(0));
    for _ in 0..2 {
        let released = released.clone();
        control.register_cleanup(move || released.set(released.get() + 1));
    }
    control.cancel();
    control.cancel();
    let late = released.clone();
    control.register_cleanup(move || late.set(late.get() + 1));
    assert_eq!(released.get(), 3);
}

#[test]
fn completed_start_transfers_cleanup_ownership() {
    let control = MicrophoneStartControl::default();
    control.register_cleanup(|| panic!("published session owns cleanup"));
    control.disarm();
    control.cancel();
}
