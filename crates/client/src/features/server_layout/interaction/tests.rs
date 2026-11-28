use super::*;
use cheenhub_contracts::server_layout::FolderPosition;
use uuid::Uuid;

fn server(id: u128) -> ServerRef {
    ServerRef {
        instance_id: Uuid::from_u128(1),
        server_id: Uuid::from_u128(id),
    }
}

#[test]
fn grouping_requires_delay_and_creates_folder_at_target() {
    let (a, b) = (server(1), server(2));
    let target = DropTarget::Group(b);

    assert!(target.needs_delay());
    assert!(
        matches!(target.operation(MenuEntity::Server(a)),Some(LayoutOperation::CreateFolder {anchor,name,servers,..}) if anchor == b && name == "Новая папка" && servers == vec![b,a])
    );
    assert!(target.operation(MenuEntity::Server(b)).is_none());
}

#[test]
fn folder_cannot_be_grouped_or_nested() {
    let folder_id = Uuid::from_u128(4);
    let source = MenuEntity::Folder(folder_id);
    let into = DropTarget::Move(MovePosition::IntoFolder {
        folder_id: Uuid::from_u128(5),
        position: FolderPosition::Last,
    });

    assert!(into.needs_delay());
    assert!(into.operation(source).is_none());
    assert!(DropTarget::Group(server(2)).operation(source).is_none());
    assert!(
        matches!(DropTarget::Move(MovePosition::Last).operation(source),Some(LayoutOperation::MoveFolder {folder_id:id,..}) if id == folder_id)
    );
}
