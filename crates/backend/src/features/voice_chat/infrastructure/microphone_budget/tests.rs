use super::*;
use std::time::Duration;

#[test]
fn microphone_budget_limits_payload_and_refills_using_server_time() {
    let now = Instant::now();
    let mut budget = Budget::new(32_000, now);

    assert!(budget.admit(8_000, now));
    assert!(!budget.admit(1, now));
    assert!(budget.admit(400, now + Duration::from_millis(100)));
    assert!(!budget.admit(1, now + Duration::from_millis(100)));
}

#[test]
fn lowering_and_raising_limit_does_not_reset_budget() {
    let now = Instant::now();
    let mut budget = Budget::new(96_000, now);
    budget.set_limit(16_000, now);
    assert!(budget.admit(4_000, now));
    budget.set_limit(96_000, now);
    assert!(!budget.admit(1, now));
    assert!(budget.admit(1_200, now + Duration::from_millis(100)));
}
