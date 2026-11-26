use super::*;
use futures_util::FutureExt;

#[test]
fn next_capture_waits_until_previous_reservation_is_released() {
    let slot = Arc::new(Mutex::new(false));
    let first = reserve(slot.clone()).now_or_never().unwrap().unwrap();
    let mut next = Box::pin(reserve(slot));

    assert!(next.as_mut().now_or_never().is_none());
    drop(first);

    assert!(next.now_or_never().unwrap().is_ok());
}

#[test]
fn failed_cleanup_prevents_next_capture() {
    let slot = Arc::new(Mutex::new(false));
    let mut first = reserve(slot.clone()).now_or_never().unwrap().unwrap();
    first.invalidate();
    drop(first);

    assert!(reserve(slot).now_or_never().unwrap().is_err());
}
