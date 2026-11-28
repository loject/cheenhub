use super::*;
use cheenhub_contracts::server_layout::{MovePosition, ServerRef, SidebarItem};

fn request(instance_id: Uuid, server_id: Uuid, revision: u64) -> LayoutOperationRequest {
    LayoutOperationRequest {
        operation_id: Uuid::new_v4(),
        expected_generation: instance_id,
        expected_revision: revision,
        operation: LayoutOperation::MoveServer {
            server: ServerRef {
                instance_id,
                server_id,
            },
            position: MovePosition::Last,
        },
    }
}

#[test]
fn stale_revision_cannot_overwrite_new_membership() {
    let instance = Uuid::new_v4();
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    let mut layout = SidebarLayout::default();
    let command = request(instance, ids[0], 0);

    let status = process(&mut layout, instance, instance, &ids, Some(&command), None).unwrap();

    assert_eq!(status, Some(LayoutOperationStatus::Conflict));
    assert_eq!(layout.revision, 1);
    assert_eq!(
        layout.items[0],
        SidebarItem::Server(ServerRef {
            instance_id: instance,
            server_id: ids[0]
        })
    );
}

#[test]
fn duplicate_operation_does_not_increment_revision() {
    let instance = Uuid::new_v4();
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    let mut layout = SidebarLayout::default();
    process(&mut layout, instance, instance, &ids, None, None).unwrap();
    let command = request(instance, ids[0], layout.revision);
    assert_eq!(
        process(&mut layout, instance, instance, &ids, Some(&command), None).unwrap(),
        Some(LayoutOperationStatus::Applied)
    );
    let saved = layout.clone();

    let status = process(
        &mut layout,
        instance,
        instance,
        &ids,
        Some(&command),
        Some(&command.operation),
    )
    .unwrap();

    assert_eq!(status, Some(LayoutOperationStatus::AlreadyApplied));
    assert_eq!(layout, saved);
}

#[test]
fn reused_operation_id_with_different_payload_is_invalid() {
    let instance = Uuid::new_v4();
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    let mut layout = SidebarLayout::default();
    process(&mut layout, instance, instance, &ids, None, None).unwrap();
    let original = request(instance, ids[0], layout.revision);
    let changed = request(instance, ids[1], layout.revision);
    let saved = layout.clone();

    let status = process(
        &mut layout,
        instance,
        instance,
        &ids,
        Some(&changed),
        Some(&original.operation),
    )
    .unwrap();

    assert_eq!(status, Some(LayoutOperationStatus::Invalid));
    assert_eq!(layout, saved);
}

#[test]
fn previous_backend_generation_cannot_mutate_reused_revision() {
    let instance = Uuid::new_v4();
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    let mut layout = SidebarLayout::default();
    process(&mut layout, instance, instance, &ids, None, None).unwrap();
    let command = request(instance, ids[0], layout.revision);
    let saved = layout.clone();

    let status = process(
        &mut layout,
        instance,
        Uuid::new_v4(),
        &ids,
        Some(&command),
        None,
    )
    .unwrap();

    assert_eq!(status, Some(LayoutOperationStatus::Conflict));
    assert_eq!(layout, saved);
}
