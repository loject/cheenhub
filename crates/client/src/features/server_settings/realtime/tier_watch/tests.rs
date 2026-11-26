//! Проверки повторной регистрации наблюдателя после ошибок realtime.

use super::*;

#[test]
fn watch_retries_transport_and_internal_errors() {
    assert!(should_retry_watch(None));
    assert!(should_retry_watch(Some(RejectionCode::InternalError)));
}

#[test]
fn watch_does_not_retry_permanent_rejections() {
    for code in [
        RejectionCode::Unauthorized,
        RejectionCode::BadRequest,
        RejectionCode::UnsupportedModule,
        RejectionCode::UnsupportedMessage,
    ] {
        assert!(!should_retry_watch(Some(code)), "{code:?}");
    }
}
