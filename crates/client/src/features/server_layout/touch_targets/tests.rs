use super::*;
use cheenhub_contracts::server_layout::ServerRef;

fn server(id: u128) -> MenuEntity {
    MenuEntity::Server(ServerRef {
        instance_id: Uuid::from_u128(1),
        server_id: Uuid::from_u128(id),
    })
}

#[test]
fn center_groups_servers_but_edges_sort() {
    let (a, b) = (server(1), server(2));
    let MenuEntity::Server(reference) = b else {
        unreachable!()
    };

    assert_eq!(target(a, b, None, 0.5), Some(DropTarget::Group(reference)));
    assert_eq!(
        target(a, b, None, 0.1),
        Some(DropTarget::Move(MovePosition::Before(reference)))
    );
    assert_eq!(
        target(a, b, None, 0.9),
        Some(DropTarget::Move(MovePosition::After(reference)))
    );
}

#[test]
fn inner_target_sorts_servers_and_rejects_folder_drag() {
    let folder_id = Uuid::from_u128(10);
    let (a, b) = (server(1), server(2));
    let MenuEntity::Server(reference) = b else {
        unreachable!()
    };

    assert_eq!(
        target(a, b, Some(folder_id), 0.9),
        Some(DropTarget::Move(MovePosition::IntoFolder {
            folder_id,
            position: FolderPosition::After(reference)
        }))
    );
    assert_eq!(
        target(MenuEntity::Folder(folder_id), b, Some(folder_id), 0.5),
        None
    );
    assert_eq!(target(a, a, None, 0.5), None);
}

#[test]
fn hidden_folder_rows_do_not_intercept_touch_drop() {
    let (source, hidden, visible) = (server(1), server(2), server(3));
    let MenuEntity::Server(reference) = visible else {
        unreachable!()
    };
    let rows = [
        RowBounds {
            entity: hidden,
            parent: Some(Uuid::from_u128(10)),
            top: 24.0,
            height: 0.0,
            clip: None,
        },
        RowBounds {
            entity: visible,
            parent: None,
            top: 0.0,
            height: 48.0,
            clip: None,
        },
    ];

    assert_eq!(
        find_target(&rows, source, 24.0, 0.0, 100.0),
        Some(DropTarget::Group(reference))
    );
}

#[test]
fn cached_content_coordinates_follow_scroll_without_remeasuring_rows() {
    let (a, b, c) = (server(1), server(2), server(3));
    let rows = vec![
        RowBounds {
            entity: b,
            parent: None,
            top: 0.0,
            height: 48.0,
            clip: None,
        },
        RowBounds {
            entity: c,
            parent: None,
            top: 100.0,
            height: 48.0,
            clip: None,
        },
    ];
    let MenuEntity::Server(b_ref) = b else {
        unreachable!()
    };
    let MenuEntity::Server(c_ref) = c else {
        unreachable!()
    };

    let geometry = Geometry {
        epoch: 1,
        width: 48.0,
        height: 48.0,
        content_height: 148.0,
        rows: Rc::new(rows),
    };

    assert_eq!(
        geometry.target_at_offset(a, 24.0, 0.0),
        Some(DropTarget::Group(b_ref))
    );
    // Палец неподвижен, но прокрутка сменила сервер непосредственно перед отпусканием.
    assert_eq!(
        geometry.target_at_offset(a, 24.0, 100.0),
        Some(DropTarget::Group(c_ref))
    );
    assert_eq!(geometry.target_at_offset(a, 24.0, 50.0), None);
}

#[test]
fn partially_revealed_folder_row_only_accepts_drop_in_visible_area() {
    let (a, b) = (server(1), server(2));
    let folder = Uuid::from_u128(10);
    let row = RowBounds {
        entity: b,
        parent: Some(folder),
        top: 40.0,
        height: 48.0,
        clip: Some((40.0, 50.0)),
    };
    assert!(find_target(&[row], a, 45.0, 0.0, 100.0).is_some());
    assert!(find_target(&[row], a, 55.0, 0.0, 100.0).is_none());
    assert!(find_target(&[row], a, 80.0, 0.0, 100.0).is_none());
}
