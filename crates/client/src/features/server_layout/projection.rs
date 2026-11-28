//! Проекция конфигурации на доступный каталог без изменения подтверждённого состава папок.

use super::ordering::reference;
use cheenhub_contracts::server_layout::{LayoutSnapshot, ServerFolder, SidebarItem};
use std::collections::HashMap;

/// Элемент отображения с актуальными метаданными каталога.
#[derive(Clone, PartialEq)]
pub(super) enum Entry<T> {
    /// Сервер вне папки.
    Server(T),
    /// Папка и доступные для отображения серверы в её внутреннем порядке.
    Folder(ServerFolder, Vec<T>),
}

/// Формирует список для онлайн- и офлайн-каталога.
/// Папки без доступных серверов остаются в снимке, но не отображаются.
/// Дополнительные серверы отображаются только если вызывающий код подтвердил,
/// что загрузка каталога началась после получения текущего снимка раскладки.
/// Устаревший каталог не восстанавливает ссылки, исключённые свежим снимком.
/// До получения первого снимка отображается исходный каталог.
pub(super) fn project<T>(
    catalog: Vec<T>,
    snapshot: Option<&LayoutSnapshot>,
    include_unordered: bool,
    id: impl Fn(&T) -> &str,
) -> Vec<Entry<T>> {
    let Some(snapshot) = snapshot else {
        return catalog.into_iter().map(Entry::Server).collect();
    };
    let indices: HashMap<_, _> = catalog
        .iter()
        .enumerate()
        .filter_map(|(index, server)| {
            reference(snapshot.instance_id, id(server)).map(|reference| (reference, index))
        })
        .collect();
    let mut remaining = catalog.into_iter().map(Some).collect::<Vec<_>>();
    let mut take = |server| {
        indices
            .get(&server)
            .and_then(|index| remaining[*index].take())
    };
    let mut entries = Vec::new();
    for item in &snapshot.layout.items {
        match item {
            SidebarItem::Server(server) => {
                if let Some(server) = take(*server) {
                    entries.push(Entry::Server(server));
                }
            }
            SidebarItem::Folder(folder) => {
                let members: Vec<_> = folder
                    .servers
                    .iter()
                    .filter_map(|server| take(*server))
                    .collect();
                if !members.is_empty() {
                    entries.push(Entry::Folder(folder.clone(), members));
                }
            }
        }
    }
    if include_unordered {
        entries.extend(remaining.into_iter().flatten().map(Entry::Server));
    }
    entries
}

#[cfg(test)]
mod tests;
