//! Проекция персонального порядка на текущий каталог серверов.

use cheenhub_contracts::server_layout::{
    FolderPosition, LayoutOperation, LayoutSnapshot, MovePosition, ServerRef, SidebarItem,
};
use uuid::Uuid;

pub(super) fn reference(instance_id: Uuid, server_id: &str) -> Option<ServerRef> {
    Some(ServerRef {
        instance_id,
        server_id: Uuid::parse_str(server_id).ok()?,
    })
}

/// Определяет, есть ли в раскладке доступные действия сортировки или управления папками.
pub(super) fn has_layout_actions(snapshot: &LayoutSnapshot) -> bool {
    snapshot.layout.items.len() > 1
        || snapshot
            .layout
            .items
            .iter()
            .any(|item| matches!(item, SidebarItem::Folder(_)))
}

pub(super) fn commands(
    snapshot: &LayoutSnapshot,
    server: ServerRef,
) -> Vec<(&'static str, MovePosition)> {
    let items = &snapshot.layout.items;
    let Some(index) = items
        .iter()
        .position(|item| *item == SidebarItem::Server(server))
    else {
        return Vec::new();
    };
    let mut result = Vec::new();
    if index > 0 {
        let previous = match &items[index - 1] {
            SidebarItem::Server(server) => MovePosition::Before(*server),
            SidebarItem::Folder(folder) => MovePosition::BeforeFolder(folder.id),
        };
        result.push(("Переместить вверх", previous));
        result.push(("Переместить в начало", MovePosition::First));
    }
    if let Some(next) = items.get(index + 1) {
        let position = match next {
            SidebarItem::Server(server) => MovePosition::After(*server),
            SidebarItem::Folder(folder) => MovePosition::AfterFolder(folder.id),
        };
        result.push(("Переместить вниз", position));
        result.push(("Переместить в конец", MovePosition::Last));
    }
    result
}

#[cfg(test)]
mod tests;

/// Возвращает допустимые команды сервера, включая перемещение между папками.
pub(super) fn menu_commands(
    snapshot: &LayoutSnapshot,
    server: ServerRef,
) -> Vec<(String, super::interaction::MenuAction)> {
    use super::interaction::MenuAction;
    let mut result = Vec::new();
    let parent = snapshot.layout.items.iter().find_map(|item| match item {
        SidebarItem::Folder(folder) if folder.servers.contains(&server) => Some(folder),
        _ => None,
    });
    let mut push = |label: String, position| {
        result.push((
            label,
            MenuAction::Apply(LayoutOperation::MoveServer { server, position }),
        ))
    };
    if let Some(folder) = parent {
        if let Some(index) = folder.servers.iter().position(|item| *item == server) {
            let mut inside = |label: &str, position| {
                push(
                    label.to_owned(),
                    MovePosition::IntoFolder {
                        folder_id: folder.id,
                        position,
                    },
                )
            };
            if index > 0 {
                inside(
                    "Переместить вверх",
                    FolderPosition::Before(folder.servers[index - 1]),
                );
                inside("В начало папки", FolderPosition::First);
            }
            if let Some(next) = folder.servers.get(index + 1) {
                inside("Переместить вниз", FolderPosition::After(*next));
                inside("В конец папки", FolderPosition::Last);
            }
        }
        push(
            "Извлечь из папки".to_owned(),
            MovePosition::AfterFolder(folder.id),
        );
    } else {
        for (label, position) in commands(snapshot, server) {
            push(label.to_owned(), position);
        }
    }
    for item in &snapshot.layout.items {
        if let SidebarItem::Folder(folder) = item
            && parent.is_none_or(|parent| parent.id != folder.id)
        {
            push(
                format!("В папку: {}", folder.name),
                MovePosition::IntoFolder {
                    folder_id: folder.id,
                    position: FolderPosition::Last,
                },
            );
        }
    }
    if parent.is_none()
        && snapshot
            .layout
            .items
            .iter()
            .filter(|item| matches!(item, SidebarItem::Server(_)))
            .count()
            >= 2
    {
        result.push(("Создать папку".to_owned(), MenuAction::CreateFolder(server)));
    }
    result
}

/// Формирует команды папки относительно соседей верхнего уровня.
pub(super) fn folder_commands(
    snapshot: &LayoutSnapshot,
    folder_id: Uuid,
) -> Vec<(String, super::interaction::MenuAction)> {
    use super::{folder_dialog::DialogKind, interaction::MenuAction};
    let items = &snapshot.layout.items;
    let Some(index) = items
        .iter()
        .position(|item| matches!(item,SidebarItem::Folder(folder) if folder.id == folder_id))
    else {
        return Vec::new();
    };
    let mut result = Vec::new();
    let mut push = |label: &str, position| {
        result.push((
            label.to_owned(),
            MenuAction::Apply(LayoutOperation::MoveFolder {
                folder_id,
                position,
            }),
        ))
    };
    if index > 0 {
        let position = match &items[index - 1] {
            SidebarItem::Server(server) => MovePosition::Before(*server),
            SidebarItem::Folder(folder) => MovePosition::BeforeFolder(folder.id),
        };
        push("Переместить вверх", position);
        push("Переместить в начало", MovePosition::First);
    }
    if let Some(next) = items.get(index + 1) {
        let position = match next {
            SidebarItem::Server(server) => MovePosition::After(*server),
            SidebarItem::Folder(folder) => MovePosition::AfterFolder(folder.id),
        };
        push("Переместить вниз", position);
        push("Переместить в конец", MovePosition::Last);
    }
    result.extend(
        [
            ("Переименовать", DialogKind::Rename),
            ("Изменить цвет", DialogKind::Color),
            ("Расформировать папку", DialogKind::Dissolve),
        ]
        .into_iter()
        .map(|(label, kind)| (label.to_owned(), MenuAction::EditFolder(folder_id, kind))),
    );
    result
}
