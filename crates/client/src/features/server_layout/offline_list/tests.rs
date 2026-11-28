use super::*;
use uuid::Uuid;

#[test]
fn offline_preview_requires_matching_shell_identity() {
    let cached = Uuid::from_u128(1);
    let other = Uuid::from_u128(2);

    assert!(matches_expected_user(cached, Some(&cached.to_string())));
    assert!(!matches_expected_user(cached, Some(&other.to_string())));
    assert!(!matches_expected_user(cached, Some("invalid")));
}

#[test]
fn offline_start_without_loaded_profile_accepts_verified_identity() {
    assert!(matches_expected_user(Uuid::from_u128(1), None));
}
