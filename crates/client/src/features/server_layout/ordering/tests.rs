use super::*;
use cheenhub_contracts::rest::ServerSummary;
use cheenhub_contracts::server_layout::SidebarLayout;

fn server(id: u128) -> ServerSummary {
    ServerSummary {
        id: Uuid::from_u128(id).to_string(),
        name: id.to_string(),
        avatar_url: None,
        is_owner: false,
        is_member: true,
        roles: Vec::new(),
        member_role_ids: Vec::new(),
    }
}

fn snapshot(ids: &[u128]) -> LayoutSnapshot {
    let instance_id = Uuid::from_u128(42);
    LayoutSnapshot {
        instance_id,
        generation: Uuid::from_u128(42),
        layout: SidebarLayout {
            revision: 1,
            items: ids
                .iter()
                .map(|id| {
                    SidebarItem::Server(ServerRef {
                        instance_id,
                        server_id: Uuid::from_u128(*id),
                    })
                })
                .collect(),
        },
    }
}

#[test]
fn projection_keeps_catalog_metadata_and_hides_unconfirmed_servers() {
    let mut second = server(2);
    second.name = "Актуальное название".to_owned();
    let catalog = vec![server(1), second.clone(), server(3), server(4)];

    let actual =
        super::super::projection::project(catalog, Some(&snapshot(&[2, 1, 9])), false, |server| {
            server.id.as_str()
        })
        .into_iter()
        .map(|entry| match entry {
            super::super::projection::Entry::Server(server) => server,
            _ => panic!("unexpected folder"),
        })
        .collect::<Vec<_>>();

    assert_eq!(actual, vec![second, server(1)]);
}

#[test]
fn empty_and_single_server_layouts_disable_sorting_interactions() {
    assert!(!has_layout_actions(&snapshot(&[])));
    assert!(!has_layout_actions(&snapshot(&[1])));
    assert!(has_layout_actions(&snapshot(&[1, 2])));
}

#[test]
fn single_folder_keeps_management_actions_available() {
    let mut snapshot = snapshot(&[1, 2]);
    let a = reference(snapshot.instance_id, &Uuid::from_u128(1).to_string()).unwrap();
    let b = reference(snapshot.instance_id, &Uuid::from_u128(2).to_string()).unwrap();
    snapshot
        .layout
        .apply(&LayoutOperation::CreateFolder {
            folder_id: Uuid::from_u128(10),
            name: "Команда".into(),
            anchor: a,
            servers: vec![a, b],
        })
        .unwrap();

    assert_eq!(snapshot.layout.items.len(), 1);
    assert!(has_layout_actions(&snapshot));
}

#[test]
fn first_server_has_only_forward_commands() {
    let snapshot = snapshot(&[1, 2]);
    let server = reference(snapshot.instance_id, &Uuid::from_u128(1).to_string()).unwrap();

    let actual = commands(&snapshot, server);

    assert_eq!(actual.len(), 2);
    assert!(matches!(actual[0].1, MovePosition::After(_)));
    assert_eq!(actual[1].1, MovePosition::Last);
}

#[test]
fn inner_server_commands_preserve_folder_and_offer_extraction() {
    use super::super::interaction::MenuAction;
    let mut snapshot = snapshot(&[1, 2, 3]);
    let a = reference(snapshot.instance_id, &Uuid::from_u128(1).to_string()).unwrap();
    let b = reference(snapshot.instance_id, &Uuid::from_u128(2).to_string()).unwrap();
    let folder_id = Uuid::from_u128(10);
    snapshot
        .layout
        .apply(&LayoutOperation::CreateFolder {
            folder_id,
            name: "Команда".into(),
            anchor: a,
            servers: vec![a, b],
        })
        .unwrap();

    let commands = menu_commands(&snapshot, a);

    assert!(commands.iter().any(|(_,action)| matches!(action,MenuAction::Apply(LayoutOperation::MoveServer { server,position:MovePosition::IntoFolder { folder_id:id,position:FolderPosition::After(anchor) } }) if *server == a && *id == folder_id && *anchor == b)));
    assert!(commands.iter().any(|(_,action)| matches!(action,MenuAction::Apply(LayoutOperation::MoveServer { position:MovePosition::AfterFolder(id),.. }) if *id == folder_id)));
    assert!(
        !commands
            .iter()
            .any(|(_, action)| matches!(action, MenuAction::CreateFolder(_)))
    );
}

#[test]
fn folder_commands_offer_moves_and_explicit_confirmation_intent() {
    use super::super::{folder_dialog::DialogKind, interaction::MenuAction};
    let mut snapshot = snapshot(&[1, 2, 3]);
    let a = reference(snapshot.instance_id, &Uuid::from_u128(1).to_string()).unwrap();
    let b = reference(snapshot.instance_id, &Uuid::from_u128(2).to_string()).unwrap();
    let folder_id = Uuid::from_u128(10);
    snapshot
        .layout
        .apply(&LayoutOperation::CreateFolder {
            folder_id,
            name: "Команда".into(),
            anchor: a,
            servers: vec![a, b],
        })
        .unwrap();

    let commands = folder_commands(&snapshot, folder_id);

    assert!(commands.iter().any(|(_, action)| matches!(
        action,
        MenuAction::Apply(LayoutOperation::MoveFolder {
            position: MovePosition::Last,
            ..
        })
    )));
    assert!(commands.iter().any(|(_,action)| matches!(action,MenuAction::EditFolder(id,DialogKind::Dissolve) if *id == folder_id)));
    assert!(!commands.iter().any(|(_, action)| matches!(
        action,
        MenuAction::Apply(LayoutOperation::DissolveFolder { .. })
    )));
}
