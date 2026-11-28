use super::*;

fn server(instance: u128, id: u128) -> ServerRef {
    ServerRef {
        instance_id: Uuid::from_u128(instance),
        server_id: Uuid::from_u128(id),
    }
}

fn layout(servers: &[ServerRef]) -> SidebarLayout {
    SidebarLayout {
        revision: 7,
        items: servers.iter().copied().map(SidebarItem::Server).collect(),
    }
}

#[test]
fn move_after_anchor_preserves_other_items_and_revision() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let mut actual = layout(&[a, b, c]);

    actual
        .apply(&LayoutOperation::MoveServer {
            server: a,
            position: MovePosition::After(b),
        })
        .unwrap();

    assert_eq!(actual, layout(&[b, a, c]));
}

#[test]
fn move_before_anchor_from_later_position() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let mut actual = layout(&[a, b, c]);

    actual
        .apply(&LayoutOperation::MoveServer {
            server: c,
            position: MovePosition::Before(a),
        })
        .unwrap();

    assert_eq!(actual, layout(&[c, a, b]));
}

#[test]
fn move_to_list_boundaries() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let mut actual = layout(&[a, b, c]);

    actual
        .apply(&LayoutOperation::MoveServer {
            server: a,
            position: MovePosition::Last,
        })
        .unwrap();
    assert_eq!(actual, layout(&[b, c, a]));
    actual
        .apply(&LayoutOperation::MoveServer {
            server: a,
            position: MovePosition::First,
        })
        .unwrap();
    assert_eq!(actual, layout(&[a, b, c]));
}

#[test]
fn invalid_move_preserves_original_layout() {
    let (a, b, missing) = (server(1, 1), server(1, 2), server(1, 3));
    let original = layout(&[a, b]);
    let mut actual = original.clone();
    let cases = [
        (
            missing,
            MovePosition::First,
            LayoutOperationError::MissingServer,
        ),
        (
            a,
            MovePosition::Before(missing),
            LayoutOperationError::MissingAnchor,
        ),
        (a, MovePosition::After(a), LayoutOperationError::SelfAnchor),
    ];

    for (server, position, error) in cases {
        assert_eq!(
            actual.apply(&LayoutOperation::MoveServer { server, position }),
            Err(error)
        );
        assert_eq!(actual, original);
    }
}

#[test]
fn reconcile_removes_departed_servers_and_appends_new_servers_without_touching_other_instances() {
    let (a, b, c, foreign) = (server(1, 1), server(1, 2), server(1, 3), server(2, 1));
    let mut actual = layout(&[b, foreign, a, a]);
    let available = [a.server_id, c.server_id, c.server_id];

    assert!(actual.reconcile_instance(a.instance_id, &available));

    assert_eq!(actual, layout(&[foreign, a, c]));
    assert!(!actual.reconcile_instance(a.instance_id, &available));
}

#[test]
fn server_identity_includes_instance() {
    let (a, b) = (server(1, 1), server(2, 1));
    let mut actual = layout(&[a, b]);

    actual
        .apply(&LayoutOperation::MoveServer {
            server: b,
            position: MovePosition::First,
        })
        .unwrap();

    assert_eq!(actual, layout(&[b, a]));
}

#[test]
fn layout_serialization_preserves_order_and_identity() {
    let original = layout(&[server(1, 1), server(2, 1)]);
    let json = serde_json::to_value(&original).unwrap();

    assert_eq!(json["items"][0]["type"], "server");
    assert_eq!(
        serde_json::from_value::<SidebarLayout>(json).unwrap(),
        original
    );
}

fn grouped(a: ServerRef, b: ServerRef, c: ServerRef) -> (SidebarLayout, Uuid) {
    let id = Uuid::from_u128(99);
    let mut actual = layout(&[a, b, c]);
    actual
        .apply(&LayoutOperation::CreateFolder {
            folder_id: id,
            name: "Команда".into(),
            anchor: b,
            servers: vec![b, a],
        })
        .unwrap();
    (actual, id)
}

#[test]
fn creation_uses_anchor_and_preserves_visual_order() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let (actual, id) = grouped(a, b, c);

    assert_eq!(actual.folder(id).unwrap().servers, vec![a, b]);
    assert!(matches!(&actual.items[0], SidebarItem::Folder(folder) if folder.id == id));
    assert_eq!(actual.items[1], SidebarItem::Server(c));
    assert_eq!(actual.revision, 7);
}

#[test]
fn extracting_from_two_member_folder_preserves_remaining_position() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let (mut actual, id) = grouped(a, b, c);

    actual
        .apply(&LayoutOperation::MoveServer {
            server: a,
            position: MovePosition::Last,
        })
        .unwrap();

    assert_eq!(actual, layout(&[b, c, a]));
    assert!(actual.folder(id).is_none());
}

#[test]
fn moving_inside_two_member_folder_does_not_dissolve_it() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let (mut actual, id) = grouped(a, b, c);

    actual
        .apply(&LayoutOperation::MoveServer {
            server: a,
            position: MovePosition::IntoFolder {
                folder_id: id,
                position: FolderPosition::After(b),
            },
        })
        .unwrap();

    assert_eq!(actual.folder(id).unwrap().servers, vec![b, a]);
}

#[test]
fn membership_loss_dissolves_singleton_but_retains_foreign_server() {
    let (a, b, c, d) = (server(1, 1), server(2, 2), server(1, 3), server(1, 4));
    let (mut actual, _) = grouped(a, b, c);

    assert!(actual.reconcile_instance(a.instance_id, &[c.server_id, d.server_id]));

    assert_eq!(actual, layout(&[b, c, d]));
}

#[test]
fn invalid_folder_operations_leave_layout_intact() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let (mut actual, id) = grouped(a, b, c);
    let original = actual.clone();
    let cases = [
        (
            LayoutOperation::CreateFolder {
                folder_id: Uuid::new_v4(),
                name: "x".into(),
                anchor: c,
                servers: vec![c, c],
            },
            LayoutOperationError::InvalidFolderMembers,
        ),
        (
            LayoutOperation::MoveFolder {
                folder_id: id,
                position: MovePosition::IntoFolder {
                    folder_id: id,
                    position: FolderPosition::First,
                },
            },
            LayoutOperationError::NestedFolder,
        ),
        (
            LayoutOperation::MoveServer {
                server: a,
                position: MovePosition::Before(b),
            },
            LayoutOperationError::MissingAnchor,
        ),
        (
            LayoutOperation::RenameFolder {
                folder_id: id,
                name: "  ".into(),
            },
            LayoutOperationError::EmptyFolderName,
        ),
    ];
    for (operation, error) in cases {
        assert_eq!(actual.apply(&operation), Err(error));
        assert_eq!(actual, original);
    }
}

#[test]
fn manual_dissolve_keeps_internal_order_at_folder_position() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let (mut actual, id) = grouped(a, b, c);
    actual
        .apply(&LayoutOperation::MoveFolder {
            folder_id: id,
            position: MovePosition::Last,
        })
        .unwrap();

    actual
        .apply(&LayoutOperation::DissolveFolder { folder_id: id })
        .unwrap();

    assert_eq!(actual, layout(&[c, a, b]));
}

#[test]
fn folder_wire_format_round_trips() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let (actual, _) = grouped(a, b, c);
    let json = serde_json::to_value(&actual).unwrap();

    assert_eq!(json["items"][0]["type"], "folder");
    assert_eq!(
        serde_json::from_value::<SidebarLayout>(json).unwrap(),
        actual
    );
}

#[test]
fn oversized_raw_folder_name_is_rejected_even_with_short_trimmed_value() {
    let (a, b, c) = (server(1, 1), server(1, 2), server(1, 3));
    let (mut actual, id) = grouped(a, b, c);
    let original = actual.clone();
    let name = format!("{}x", " ".repeat(MAX_FOLDER_NAME_INPUT_BYTES));

    let result = actual.apply(&LayoutOperation::RenameFolder {
        folder_id: id,
        name,
    });

    assert_eq!(result, Err(LayoutOperationError::FolderNameTooLong));
    assert_eq!(actual, original);
}

#[test]
fn oversized_raw_folder_name_cannot_create_folder() {
    let (a, b) = (server(1, 1), server(1, 2));
    let mut actual = layout(&[a, b]);
    let original = actual.clone();
    let name = format!("{}x", " ".repeat(MAX_FOLDER_NAME_INPUT_BYTES));

    let result = actual.apply(&LayoutOperation::CreateFolder {
        folder_id: Uuid::new_v4(),
        name,
        anchor: a,
        servers: vec![a, b],
    });

    assert_eq!(result, Err(LayoutOperationError::FolderNameTooLong));
    assert_eq!(actual, original);
}

#[test]
fn folder_name_limit_is_shared_by_creation_and_rename() {
    let (a, b) = (server(1, 1), server(1, 2));
    let id = Uuid::from_u128(99);
    let mut actual = layout(&[a, b]);
    let original = actual.clone();
    let too_long = "я".repeat(MAX_FOLDER_NAME_CHARS + 1);

    assert_eq!(
        actual.apply(&LayoutOperation::CreateFolder {
            folder_id: id,
            name: too_long.clone(),
            anchor: a,
            servers: vec![a, b]
        }),
        Err(LayoutOperationError::FolderNameTooLong)
    );
    assert_eq!(actual, original);
    actual
        .apply(&LayoutOperation::CreateFolder {
            folder_id: id,
            name: "я".repeat(MAX_FOLDER_NAME_CHARS),
            anchor: a,
            servers: vec![a, b],
        })
        .unwrap();
    let original = actual.clone();
    assert_eq!(
        actual.apply(&LayoutOperation::RenameFolder {
            folder_id: id,
            name: too_long
        }),
        Err(LayoutOperationError::FolderNameTooLong)
    );
    assert_eq!(actual, original);
}

#[test]
fn oversized_layout_allows_recovery_but_rejects_growth() {
    let (mut actual, id) = grouped(server(1, 1), server(1, 2), server(1, 3));
    actual
        .items
        .extend((100..12_000).map(|id| SidebarItem::Server(server(1, id))));
    assert!(serde_json::to_vec(&actual.items).unwrap().len() > MAX_LAYOUT_BYTES);
    let original = actual.clone();
    assert_eq!(
        actual.apply(&LayoutOperation::RenameFolder {
            folder_id: id,
            name: "я".repeat(MAX_FOLDER_NAME_CHARS)
        }),
        Err(LayoutOperationError::LayoutTooLarge)
    );
    assert_eq!(actual, original);
    actual
        .apply(&LayoutOperation::RenameFolder {
            folder_id: id,
            name: "A".into(),
        })
        .unwrap();
    assert_eq!(actual.folder(id).unwrap().name, "A");
}

#[test]
fn folder_creation_rejects_null_character_without_changing_layout() {
    let (a, b) = (server(1, 1), server(1, 2));
    let original = layout(&[a, b]);
    let mut actual = original.clone();

    let result = actual.apply(&LayoutOperation::CreateFolder {
        folder_id: Uuid::new_v4(),
        name: "a\0b".into(),
        anchor: a,
        servers: vec![a, b],
    });

    assert_eq!(result, Err(LayoutOperationError::InvalidFolderName));
    assert_eq!(actual, original);
}

#[test]
fn folder_rename_rejects_null_character_without_changing_layout() {
    let (mut actual, id) = grouped(server(1, 1), server(1, 2), server(1, 3));
    let original = actual.clone();

    let result = actual.apply(&LayoutOperation::RenameFolder {
        folder_id: id,
        name: "a\0b".into(),
    });

    assert_eq!(result, Err(LayoutOperationError::InvalidFolderName));
    assert_eq!(actual, original);
}

#[test]
fn folder_names_are_trimmed_before_length_validation() {
    let (a, b) = (server(1, 1), server(1, 2));
    let id = Uuid::new_v4();
    let mut actual = layout(&[a, b]);
    let padding = " ".repeat(300);
    let name = "я".repeat(MAX_FOLDER_NAME_CHARS);

    actual
        .apply(&LayoutOperation::CreateFolder {
            folder_id: id,
            name: format!("{padding}{name}{padding}"),
            anchor: a,
            servers: vec![a, b],
        })
        .unwrap();
    assert_eq!(actual.folder(id).unwrap().name, name);
    actual
        .apply(&LayoutOperation::RenameFolder {
            folder_id: id,
            name: format!("{padding}Команда{padding}"),
        })
        .unwrap();
    assert_eq!(actual.folder(id).unwrap().name, "Команда");
    assert_eq!(
        actual.apply(&LayoutOperation::RenameFolder {
            folder_id: id,
            name: padding
        }),
        Err(LayoutOperationError::EmptyFolderName)
    );
}
