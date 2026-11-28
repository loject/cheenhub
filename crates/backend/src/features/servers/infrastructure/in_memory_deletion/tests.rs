use super::super::{InMemoryServerStore, ServerStore};
use uuid::Uuid;

#[tokio::test]
async fn deletion_returns_only_owner_and_active_members() {
    let store = InMemoryServerStore::default();
    let owner = Uuid::from_u128(1);
    let member = Uuid::from_u128(2);
    let departed = Uuid::from_u128(3);
    let server = store.insert_server(&owner, "Test".into()).await.unwrap();
    for user in [owner, member, departed] {
        store.insert_server_member(&server.id, &user).await.unwrap();
    }
    store.leave_server(&server.id, &departed).await.unwrap();

    assert_eq!(
        store
            .delete_owned_server(&server.id, &member)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        store.delete_owned_server(&server.id, &owner).await.unwrap(),
        Some(vec![owner, member])
    );
    assert_eq!(
        store.delete_owned_server(&server.id, &owner).await.unwrap(),
        None
    );
}

#[tokio::test]
async fn accepting_invite_before_deletion_includes_new_member() {
    let store = InMemoryServerStore::default();
    let owner = Uuid::from_u128(1);
    let member = Uuid::from_u128(2);
    let server = store.insert_server(&owner, "Test".into()).await.unwrap();
    let invite = store
        .insert_server_invite(&server.id, &owner, None, None)
        .await
        .unwrap();

    let accepted = store
        .accept_server_invite(&invite.id, &member, chrono::Utc::now())
        .await
        .unwrap();
    let affected = store.delete_owned_server(&server.id, &owner).await.unwrap();

    assert!(matches!(
        accepted,
        super::super::AcceptInviteOutcome::Accepted
    ));
    assert_eq!(affected, Some(vec![owner, member]));
}

#[tokio::test]
async fn deleting_server_before_invite_acceptance_rejects_join() {
    let store = InMemoryServerStore::default();
    let owner = Uuid::from_u128(1);
    let member = Uuid::from_u128(2);
    let server = store.insert_server(&owner, "Test".into()).await.unwrap();
    let invite = store
        .insert_server_invite(&server.id, &owner, None, None)
        .await
        .unwrap();

    let affected = store.delete_owned_server(&server.id, &owner).await.unwrap();
    let accepted = store
        .accept_server_invite(&invite.id, &member, chrono::Utc::now())
        .await
        .unwrap();

    assert_eq!(affected, Some(vec![owner]));
    assert!(matches!(
        accepted,
        super::super::AcceptInviteOutcome::NotFound
    ));
    assert!(store.list_servers(&member).await.unwrap().is_empty());
}
