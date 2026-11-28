//! Согласование подтверждённого членства и нормализация состава папок.

use super::{ServerRef, SidebarItem, SidebarLayout};
use std::collections::HashSet;
use uuid::Uuid;

impl SidebarLayout {
    /// Согласует конфигурацию с полным подтверждённым каталогом одного экземпляра.
    ///
    /// Сохраняет порядок и папки, удаляет отсутствующие и дублирующиеся ссылки,
    /// добавляет новые серверы вне папок в конец. Ссылки других экземпляров
    /// не удаляются. Недоступность каталога не является потерей членства.
    /// Ревизия остаётся неизменной; результат сообщает, изменилась ли конфигурация.
    pub fn reconcile_instance(&mut self, instance_id: Uuid, server_ids: &[Uuid]) -> bool {
        let previous = self.items.clone();
        let available: HashSet<_> = server_ids.iter().copied().collect();
        let mut seen = HashSet::new();
        let mut retain = |server: ServerRef| {
            (server.instance_id != instance_id || available.contains(&server.server_id))
                && seen.insert(server)
        };
        self.items.retain_mut(|item| match item {
            SidebarItem::Server(server) => retain(*server),
            SidebarItem::Folder(folder) => {
                folder.servers.retain(|server| retain(*server));
                true
            }
        });
        normalize(&mut self.items);
        for &server_id in server_ids {
            let server = ServerRef {
                instance_id,
                server_id,
            };
            if seen.insert(server) {
                self.items.push(SidebarItem::Server(server));
            }
        }
        previous != self.items
    }
}

/// Расформировывает папки с одним сервером на их прежней позиции и удаляет пустые.
pub(super) fn normalize(items: &mut Vec<SidebarItem>) {
    items.retain_mut(|item| match item {
        SidebarItem::Folder(folder) if folder.servers.is_empty() => false,
        SidebarItem::Folder(folder) if folder.servers.len() == 1 => {
            *item = SidebarItem::Server(folder.servers[0]);
            true
        }
        _ => true,
    });
}
