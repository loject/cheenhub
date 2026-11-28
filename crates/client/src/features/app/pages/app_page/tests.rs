use super::load_profile_with_deadline;
use futures_channel::oneshot;
use futures_util::FutureExt;
use std::{cell::Cell, future, pin::pin};

#[test]
fn startup_deadline_exposes_offline_view_and_preserves_late_profile_result() {
    let (profile_sender, profile) = oneshot::channel();
    let offline = Cell::new(false);
    let mut attempt = pin!(load_profile_with_deadline(
        profile,
        future::ready(()),
        || {
            offline.set(true);
        }
    ));

    assert!(attempt.as_mut().now_or_never().is_none());
    assert!(offline.get());
    profile_sender.send("profile").unwrap();

    assert_eq!(attempt.now_or_never(), Some(Ok("profile")));
}
