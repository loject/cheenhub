use super::*;
use cheenhub_contracts::server_layout::{MovePosition, ServerRef, SidebarItem};

#[tokio::test]
async fn layouts_are_isolated_and_change_flag_tracks_committed_revisions() {
    let store = LayoutStore::default();
    let admission = crate::features::server_layout::LayoutAdmission::default();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let servers = [Uuid::new_v4(), Uuid::new_v4()];
    let (initial, _, changed) = store.process(a, &servers, None, &admission).await.unwrap();
    assert!(changed);
    let (_, _, changed) = store.process(a, &servers, None, &admission).await.unwrap();
    assert!(!changed);
    let server = ServerRef {
        instance_id: initial.instance_id,
        server_id: servers[0],
    };
    let request = LayoutOperationRequest {
        operation_id: Uuid::new_v4(),
        expected_generation: initial.generation,
        expected_revision: initial.layout.revision,
        operation: LayoutOperation::MoveServer {
            server,
            position: MovePosition::Last,
        },
    };

    let (moved, status, changed) = store
        .process(a, &servers, Some(&request), &admission)
        .await
        .unwrap();
    let (duplicate, status2, changed2) = store
        .process(a, &servers, Some(&request), &admission)
        .await
        .unwrap();
    let (other, _, _) = store.process(b, &servers, None, &admission).await.unwrap();

    assert_eq!(status, Some(LayoutOperationStatus::Applied));
    assert!(changed);
    assert_eq!(status2, Some(LayoutOperationStatus::AlreadyApplied));
    assert!(!changed2);
    assert_eq!(duplicate, moved);
    assert_eq!(other.layout.items[0], SidebarItem::Server(server));
    assert_eq!(moved.layout.items[1], SidebarItem::Server(server));
}

#[tokio::test]
async fn unchanged_operation_preserves_revision_and_records_receipt() {
    let store = LayoutStore::default();
    let admission = crate::features::server_layout::LayoutAdmission::default();
    let user = Uuid::new_v4();
    let servers = [Uuid::new_v4()];
    let (initial, _, _) = store
        .process(user, &servers, None, &admission)
        .await
        .unwrap();
    let request = LayoutOperationRequest {
        operation_id: Uuid::new_v4(),
        expected_generation: initial.generation,
        expected_revision: initial.layout.revision,
        operation: LayoutOperation::MoveServer {
            server: ServerRef {
                instance_id: initial.instance_id,
                server_id: servers[0],
            },
            position: MovePosition::Last,
        },
    };

    let (applied, status, changed) = store
        .process(user, &servers, Some(&request), &admission)
        .await
        .unwrap();
    let (repeated, repeated_status, repeated_changed) = store
        .process(user, &servers, Some(&request), &admission)
        .await
        .unwrap();

    assert_eq!(status, Some(LayoutOperationStatus::Applied));
    assert_eq!(repeated_status, Some(LayoutOperationStatus::AlreadyApplied));
    assert!(!changed);
    assert!(!repeated_changed);
    assert_eq!(applied, initial);
    assert_eq!(repeated, initial);
}

mod postgres;
