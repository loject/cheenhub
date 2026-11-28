use super::*;
use cheenhub_contracts::server_layout::{ServerRef, SidebarLayout};
use uuid::Uuid;

#[test]
fn projection_keeps_folder_order_and_unavailable_references() {
    let instance_id = Uuid::from_u128(1);
    let a = ServerRef {
        instance_id,
        server_id: Uuid::from_u128(2),
    };
    let b = ServerRef {
        instance_id,
        server_id: Uuid::from_u128(3),
    };
    let foreign = ServerRef {
        instance_id: Uuid::from_u128(4),
        server_id: a.server_id,
    };
    let folder = ServerFolder {
        id: Uuid::from_u128(5),
        name: "Команда".into(),
        color: None,
        servers: vec![b, foreign, a],
    };
    let snapshot = LayoutSnapshot {
        instance_id,
        generation: Uuid::from_u128(42),
        layout: SidebarLayout {
            revision: 1,
            items: vec![SidebarItem::Folder(folder.clone())],
        },
    };
    let extra = Uuid::from_u128(6).to_string();
    let catalog = vec![
        a.server_id.to_string(),
        extra.clone(),
        b.server_id.to_string(),
    ];

    let actual = project(catalog, Some(&snapshot), false, String::as_str);

    assert!(
        matches!(&actual[0], Entry::Folder(actual, members) if *actual == folder && *members == vec![b.server_id.to_string(),a.server_id.to_string()])
    );
    assert_eq!(actual.len(), 1);
}

#[test]
fn empty_catalog_hides_cached_folders_without_mutating_snapshot() {
    let instance_id = Uuid::from_u128(1);
    let snapshot = LayoutSnapshot {
        instance_id,
        generation: Uuid::from_u128(42),
        layout: SidebarLayout {
            revision: 1,
            items: vec![SidebarItem::Folder(ServerFolder {
                id: Uuid::from_u128(2),
                name: "Команда".into(),
                color: None,
                servers: vec![
                    ServerRef {
                        instance_id,
                        server_id: Uuid::from_u128(3),
                    },
                    ServerRef {
                        instance_id,
                        server_id: Uuid::from_u128(4),
                    },
                ],
            })],
        },
    };
    let original = snapshot.clone();

    let actual = project(Vec::<String>::new(), Some(&snapshot), false, String::as_str);

    assert!(actual.is_empty());
    assert_eq!(snapshot, original);
}

#[test]
fn confirmed_membership_hides_stale_catalog_until_new_membership_is_confirmed() {
    let instance_id = Uuid::from_u128(1);
    let server = ServerRef {
        instance_id,
        server_id: Uuid::from_u128(2),
    };
    let catalog = vec![server.server_id.to_string()];
    let mut snapshot = LayoutSnapshot {
        instance_id,
        generation: Uuid::from_u128(42),
        layout: SidebarLayout::default(),
    };

    assert!(project(catalog.clone(), Some(&snapshot), false, String::as_str).is_empty());
    let confirmed_catalog = project(catalog.clone(), Some(&snapshot), true, String::as_str);
    assert!(matches!(confirmed_catalog.as_slice(), [Entry::Server(id)] if id == &catalog[0]));
    assert!(snapshot.layout.items.is_empty());

    snapshot
        .layout
        .reconcile_instance(instance_id, &[server.server_id]);
    let actual = project(catalog.clone(), Some(&snapshot), false, String::as_str);

    assert!(matches!(actual.as_slice(), [Entry::Server(id)] if id == &catalog[0]));
}

#[test]
fn online_catalog_does_not_restore_server_removed_by_newer_layout() {
    let instance_id = Uuid::from_u128(1);
    let known = ServerRef {
        instance_id,
        server_id: Uuid::from_u128(2),
    };
    let extra = Uuid::from_u128(3).to_string();
    let snapshot = LayoutSnapshot {
        instance_id,
        generation: Uuid::from_u128(42),
        layout: SidebarLayout {
            revision: 1,
            items: vec![SidebarItem::Server(known)],
        },
    };
    let catalog = vec![extra.clone(), known.server_id.to_string()];

    let actual = project(catalog, Some(&snapshot), false, String::as_str);

    assert!(matches!(actual.as_slice(), [Entry::Server(a)] if a == &known.server_id.to_string()));
    assert!(!snapshot.layout.contains_server(ServerRef {
        instance_id,
        server_id: Uuid::from_u128(3)
    }));
}

#[test]
fn offline_catalog_keeps_newly_cached_servers_with_older_folder_snapshot() {
    let instance_id = Uuid::from_u128(1);
    let a = ServerRef {
        instance_id,
        server_id: Uuid::from_u128(2),
    };
    let b = ServerRef {
        instance_id,
        server_id: Uuid::from_u128(3),
    };
    let extra = Uuid::from_u128(4).to_string();
    let snapshot = LayoutSnapshot {
        instance_id,
        generation: Uuid::from_u128(42),
        layout: SidebarLayout {
            revision: 1,
            items: vec![SidebarItem::Folder(ServerFolder {
                id: Uuid::from_u128(5),
                name: "Команда".into(),
                color: None,
                servers: vec![b, a],
            })],
        },
    };
    let catalog = vec![
        a.server_id.to_string(),
        extra.clone(),
        b.server_id.to_string(),
    ];
    let actual = project(catalog, Some(&snapshot), true, String::as_str);

    assert!(
        matches!(actual.as_slice(), [Entry::Folder(_, members), Entry::Server(id)] if members == &vec![b.server_id.to_string(), a.server_id.to_string()] && id == &extra)
    );
}
