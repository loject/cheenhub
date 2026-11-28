//! Регрессии атомарного исключения и повторного вступления.

use super::super::{AcceptInviteOutcome, InMemoryServerStore, ServerStore};
use chrono::{Duration, Utc};
use uuid::Uuid;

#[tokio::test]
async fn excluded_member_cannot_consume_invite_until_expiry() {
    let store = InMemoryServerStore::default();
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    let server = store
        .insert_server(&owner, "Exclusion test".into())
        .await
        .unwrap();
    store
        .insert_server_member(&server.id, &member)
        .await
        .unwrap();
    let invite = store
        .insert_server_invite(&server.id, &owner, Some(1), None)
        .await
        .unwrap();
    let now = Utc::now();
    let until = now + Duration::minutes(10);

    assert!(
        store
            .exclude_server_member(&server.id, &member, &owner, until)
            .await
            .unwrap()
    );
    assert_eq!(
        store
            .accept_server_invite(&invite.id, &member, now)
            .await
            .unwrap(),
        AcceptInviteOutcome::Excluded(until)
    );
    assert!(
        store
            .find_active_server_member(&server.id, &member)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(store.count_server_invite_uses(&invite.id).await.unwrap(), 0);

    assert_eq!(
        store
            .accept_server_invite(&invite.id, &member, until)
            .await
            .unwrap(),
        AcceptInviteOutcome::Accepted
    );
    assert!(
        store
            .find_active_server_member(&server.id, &member)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(store.count_server_invite_uses(&invite.id).await.unwrap(), 1);
    store.delete_owned_server(&server.id, &owner).await.unwrap();
}
