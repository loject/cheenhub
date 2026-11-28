//! Атомарные изменения списка серверов и папок, общие для backend и клиента.

use super::{
    FolderPosition, LayoutOperation, LayoutOperationError as Error, MAX_FOLDER_NAME_CHARS,
    MAX_LAYOUT_BYTES, MovePosition, ServerFolder, ServerRef, SidebarItem, SidebarLayout,
    reconciliation::normalize,
};
use std::collections::HashSet;
use uuid::Uuid;

impl SidebarLayout {
    /// Применяет пользовательское действие, не меняя подтверждённую ревизию.
    ///
    /// При ошибке исходная конфигурация остаётся неизменной. В успешной конфигурации
    /// каждый сервер встречается один раз, папки содержат минимум два сервера.
    /// Возвращает `true`, только если состав или порядок элементов изменился.
    /// # Errors
    /// Возвращает причину отсутствия ссылки, конфликта идентификаторов или нарушения правил папок.
    pub fn apply(&mut self, operation: &LayoutOperation) -> Result<bool, Error> {
        let mut items = self.items.clone();
        match operation {
            LayoutOperation::MoveServer { server, position } => {
                move_server(&mut items, *server, *position)?
            }
            LayoutOperation::CreateFolder {
                folder_id,
                name,
                anchor,
                servers,
            } => create_folder(&mut items, *folder_id, name, *anchor, servers)?,
            LayoutOperation::MoveFolder {
                folder_id,
                position,
            } => {
                let index = folder_index(&items, *folder_id)?;
                if matches!(position, MovePosition::BeforeFolder(id) | MovePosition::AfterFolder(id) if id == folder_id)
                {
                    return Err(Error::SelfAnchor);
                }
                let folder = items.remove(index);
                let destination = top_level_position(&items, *position)?;
                items.insert(destination, folder);
            }
            LayoutOperation::RenameFolder { folder_id, name } => {
                folder_mut(&mut items, *folder_id)?.name = valid_name(name)?;
            }
            LayoutOperation::SetFolderColor { folder_id, color } => {
                folder_mut(&mut items, *folder_id)?.color = *color;
            }
            LayoutOperation::DissolveFolder { folder_id } => {
                let index = folder_index(&items, *folder_id)?;
                let SidebarItem::Folder(folder) = items.remove(index) else {
                    unreachable!()
                };
                items.splice(
                    index..index,
                    folder.servers.into_iter().map(SidebarItem::Server),
                );
            }
        }
        normalize(&mut items);
        let size = serde_json::to_vec(&items)
            .map_err(|_| Error::LayoutTooLarge)?
            .len();
        if size > MAX_LAYOUT_BYTES {
            let previous_size = serde_json::to_vec(&self.items)
                .map_err(|_| Error::LayoutTooLarge)?
                .len();
            if size > previous_size {
                return Err(Error::LayoutTooLarge);
            }
        }
        let changed = self.items != items;
        if changed {
            self.items = items;
        }
        Ok(changed)
    }
}

fn valid_name(name: &str) -> Result<String, Error> {
    if name.contains('\0') {
        return Err(Error::InvalidFolderName);
    }
    if name.len() > super::MAX_FOLDER_NAME_INPUT_BYTES {
        return Err(Error::FolderNameTooLong);
    }
    let name = name.trim();
    if name.len() > MAX_FOLDER_NAME_CHARS * 4 {
        return Err(Error::FolderNameTooLong);
    }
    if name.is_empty() {
        return Err(Error::EmptyFolderName);
    }
    if name.chars().count() > MAX_FOLDER_NAME_CHARS {
        return Err(Error::FolderNameTooLong);
    }
    Ok(name.to_owned())
}

fn folder_index(items: &[SidebarItem], folder_id: Uuid) -> Result<usize, Error> {
    items
        .iter()
        .position(|item| matches!(item, SidebarItem::Folder(folder) if folder.id == folder_id))
        .ok_or(Error::MissingFolder)
}

fn folder_mut(items: &mut [SidebarItem], folder_id: Uuid) -> Result<&mut ServerFolder, Error> {
    let index = folder_index(items, folder_id)?;
    let SidebarItem::Folder(folder) = &mut items[index] else {
        unreachable!()
    };
    Ok(folder)
}

fn top_level_position(items: &[SidebarItem], position: MovePosition) -> Result<usize, Error> {
    match position {
        MovePosition::First => Ok(0),
        MovePosition::Last => Ok(items.len()),
        MovePosition::Before(server) | MovePosition::After(server) => {
            let index = items
                .iter()
                .position(|item| *item == SidebarItem::Server(server))
                .ok_or(Error::MissingAnchor)?;
            Ok(index + usize::from(matches!(position, MovePosition::After(_))))
        }
        MovePosition::BeforeFolder(id) | MovePosition::AfterFolder(id) => {
            Ok(folder_index(items, id)?
                + usize::from(matches!(position, MovePosition::AfterFolder(_))))
        }
        MovePosition::IntoFolder { .. } => Err(Error::NestedFolder),
    }
}

fn inner_position(servers: &[ServerRef], position: FolderPosition) -> Result<usize, Error> {
    match position {
        FolderPosition::First => Ok(0),
        FolderPosition::Last => Ok(servers.len()),
        FolderPosition::Before(anchor) | FolderPosition::After(anchor) => {
            let index = servers
                .iter()
                .position(|server| *server == anchor)
                .ok_or(Error::MissingAnchor)?;
            Ok(index + usize::from(matches!(position, FolderPosition::After(_))))
        }
    }
}

fn move_server(
    items: &mut Vec<SidebarItem>,
    server: ServerRef,
    position: MovePosition,
) -> Result<(), Error> {
    let source = items
        .iter()
        .position(|item| item.servers().contains(&server))
        .ok_or(Error::MissingServer)?;
    match position {
        MovePosition::Before(anchor) | MovePosition::After(anchor) if anchor == server => {
            return Err(Error::SelfAnchor);
        }
        MovePosition::IntoFolder {
            position: FolderPosition::Before(anchor) | FolderPosition::After(anchor),
            ..
        } if anchor == server => return Err(Error::SelfAnchor),
        _ => {}
    }
    match &mut items[source] {
        SidebarItem::Server(_) => {
            items.remove(source);
        }
        SidebarItem::Folder(folder) => folder.servers.retain(|reference| *reference != server),
    }
    match position {
        MovePosition::IntoFolder {
            folder_id,
            position,
        } => {
            let folder = folder_mut(items, folder_id)?;
            let index = inner_position(&folder.servers, position)?;
            folder.servers.insert(index, server);
        }
        _ => {
            let index = top_level_position(items, position)?;
            items.insert(index, SidebarItem::Server(server));
        }
    }
    Ok(())
}

fn create_folder(
    items: &mut Vec<SidebarItem>,
    id: Uuid,
    name: &str,
    anchor: ServerRef,
    servers: &[ServerRef],
) -> Result<(), Error> {
    if folder_index(items, id).is_ok() {
        return Err(Error::DuplicateFolder);
    }
    let name = valid_name(name)?;
    let selected: HashSet<_> = servers.iter().copied().collect();
    if selected.len() < 2 || selected.len() != servers.len() || !selected.contains(&anchor) {
        return Err(Error::InvalidFolderMembers);
    }
    if !items.contains(&SidebarItem::Server(anchor)) {
        return Err(Error::MissingAnchor);
    }
    let ordered = items
        .iter()
        .flat_map(SidebarItem::servers)
        .filter(|server| selected.contains(server))
        .copied()
        .collect::<Vec<_>>();
    if ordered.len() != selected.len() {
        return Err(Error::MissingServer);
    }
    items.retain_mut(|item| match item {
        SidebarItem::Server(server) if *server == anchor => {
            *item = SidebarItem::Folder(ServerFolder {
                id,
                name: name.clone(),
                color: None,
                servers: ordered.clone(),
            });
            true
        }
        SidebarItem::Server(server) => !selected.contains(server),
        SidebarItem::Folder(folder) => {
            folder.servers.retain(|server| !selected.contains(server));
            true
        }
    });
    Ok(())
}
