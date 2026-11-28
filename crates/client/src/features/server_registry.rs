//! Реактивный реестр метаданных серверов, ролей и прав текущего пользователя.

use cheenhub_contracts::realtime::{
    ServerMemberEntry, ServerRoleEntry, ServerRoleKind, ServerRoleSummary,
};
use cheenhub_contracts::rest::ServerSummary;
use dioxus::prelude::*;

mod author_roles;
mod permissions;
mod role_events;
use author_roles::AuthorRoleCache;
pub(crate) use permissions::ServerPermissions;

/// Доступ к единому реестру в рамках текущей аутентифицированной оболочки.
#[derive(Clone, Copy)]
pub(crate) struct ServerRegistry {
    data: Signal<RegistryData>,
    author_roles: Signal<AuthorRoleCache>,
}

/// Создаёт локальный реактивный реестр для компонентов приложения.
pub(crate) fn use_server_registry() -> ServerRegistry {
    let registry = ServerRegistry {
        data: use_signal(RegistryData::default),
        author_roles: use_signal(AuthorRoleCache::default),
    };
    role_events::use_author_role_events(registry);
    registry
}

impl ServerRegistry {
    /// Возвращает актуальные роли для выбора доступа к комнате.
    pub(crate) fn roles(self, server_id: &str) -> Vec<ServerRoleSummary> {
        self.data
            .read()
            .servers
            .iter()
            .find(|server| server.id == server_id)
            .map(|server| {
                server
                    .roles
                    .iter()
                    .filter(|role| role.kind != ServerRoleKind::Owner)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Цвет ника определяется палитрой сервера и отдельно загруженными ролями автора.
    pub(crate) fn role_color(self, server_id: &str, author_user_id: &str) -> Option<String> {
        self.data
            .read()
            .role_color(server_id, author_user_id, &self.author_roles.read())
    }

    /// Поколение защищает кэш от старого ответа после изменения ролей.
    pub(crate) fn author_role_generation(self, server_id: &str) -> u64 {
        self.author_roles.read().generation(server_id)
    }

    /// Применяет адресную карту ролей только для авторов загруженной страницы.
    pub(crate) fn absorb_author_roles(
        mut self,
        server_id: &str,
        generation: u64,
        author_ids: &[String],
        assignments: &std::collections::HashMap<String, Vec<String>>,
    ) -> bool {
        self.author_roles
            .write()
            .absorb_page(server_id, generation, author_ids, assignments)
    }

    /// Авторы, отсутствующие в положительном или отрицательном кэше.
    pub(crate) fn unresolved_authors(self, server_id: &str, authors: &[String]) -> Vec<String> {
        self.author_roles.peek().unresolved(server_id, authors)
    }

    /// Отбрасывает устаревшие сведения об одном авторе.
    pub(crate) fn invalidate_author_roles(mut self, server_id: &str, user_id: &str) {
        self.author_roles
            .write()
            .invalidate_user(server_id, user_id);
    }

    /// Сбрасывает адресные назначения после изменения палитры или состава сервера.
    pub(crate) fn invalidate_server_author_roles(mut self, server_id: &str) {
        self.author_roles.write().invalidate_server(server_id);
    }

    /// Обновляет подтверждённые назначения ролей текущего пользователя.
    pub(crate) fn set_member_roles(mut self, server_id: &str, role_ids: Vec<String>) {
        if self.data.write().update_member_roles(server_id, role_ids) {
            debug!(%server_id, "updated current user roles in client server registry");
        }
    }
    /// Согласует только уже закэшированных авторов со свежим списком участников.
    pub(crate) fn set_members(mut self, server_id: &str, members: &[ServerMemberEntry]) {
        let data = self.data.read();
        let Some(server) = data.servers.iter().find(|server| server.id == server_id) else {
            return;
        };
        let mut cache = self.author_roles.write();
        for member in members {
            if cache.roles(server_id, &member.user_id).is_some() {
                cache.set_user(
                    server_id,
                    &member.user_id,
                    with_default_roles(server, &member.role_ids, member.is_owner),
                );
            }
        }
        debug!(%server_id, member_count = members.len(), "refreshed known author roles");
    }

    /// Обновляет назначения одного пользователя после действия модератора.
    pub(crate) fn set_user_roles(
        mut self,
        server_id: &str,
        user_id: &str,
        role_ids: &[String],
        is_owner: bool,
    ) {
        let data = self.data.read();
        if let Some(server) = data.servers.iter().find(|server| server.id == server_id) {
            let ids = with_default_roles(server, role_ids, is_owner);
            self.author_roles.write().set_user(server_id, user_id, ids);
            debug!(%server_id, %user_id, "updated author roles in client cache");
        }
    }

    /// Немедленно скрывает цвет ника исключённого или вышедшего участника.
    pub(crate) fn remove_user_roles(mut self, server_id: &str, user_id: &str) {
        self.author_roles
            .write()
            .invalidate_user(server_id, user_id);
        debug!(%server_id, %user_id, "invalidated departed member author roles");
    }

    /// Читает актуальный список серверов с реактивной подпиской.
    pub(crate) fn list(self) -> Vec<ServerSummary> {
        self.data.read().servers.clone()
    }

    /// Возвращает имя сервера без копирования всего реестра.
    pub(crate) fn name(self, server_id: &str) -> Option<String> {
        self.data.read().name(server_id)
    }

    /// Возвращает актуальные права пользователя на указанном сервере.
    pub(crate) fn permissions(self, server_id: &str) -> ServerPermissions {
        self.data
            .read()
            .servers
            .iter()
            .find(|server| server.id == server_id)
            .map(ServerPermissions::from_server)
            .unwrap_or_default()
    }

    /// Фиксирует поколение реестра перед асинхронной загрузкой каталога.
    pub(crate) fn catalog_generation(self) -> u64 {
        self.data.peek().generation
    }

    /// Применяет каталог только если реестр не изменился с начала запроса.
    /// Возвращает false при конфликте; вызывающий код должен повторить загрузку.
    pub(crate) fn replace_if_current(mut self, generation: u64, servers: &[ServerSummary]) -> bool {
        let mut data = self.data.write();
        let mut author_roles = self.author_roles.write();
        let accepted = data.replace_catalog(generation, servers, &mut author_roles);
        debug!(
            generation,
            current_generation = data.generation,
            server_count = servers.len(),
            accepted,
            "completed client server catalog reconciliation"
        );
        accepted
    }

    /// Добавляет сервер или заменяет его сводку после подтверждённого изменения.
    pub(crate) fn upsert(mut self, server: ServerSummary) {
        debug!(server_id = %server.id, "updated client server registry entry");
        let mut data = self.data.write();
        data.mark_changed();
        if let Some(saved) = data.servers.iter_mut().find(|saved| saved.id == server.id) {
            if saved.roles != server.roles {
                self.author_roles.write().invalidate_server(&server.id);
            }
            *saved = server;
        } else {
            data.servers.push(server);
        }
    }

    /// Удаляет сервер после выхода пользователя из него.
    pub(crate) fn remove(mut self, server_id: &str) {
        debug!(%server_id, "removed client server registry entry");
        let mut data = self.data.write();
        data.mark_changed();
        data.servers.retain(|server| server.id != server_id);
        self.author_roles.write().invalidate_server(server_id);
    }

    /// Обновляет подтверждённые роли, сохраняя остальные метаданные сервера.
    pub(crate) fn set_roles(mut self, server_id: &str, roles: &[ServerRoleEntry]) {
        let roles = roles
            .iter()
            .map(|role| ServerRoleSummary {
                role_id: role.role_id.clone(),
                name: role.name.clone(),
                color: role.color.clone(),
                kind: role.kind,
                permissions: role.permissions.clone(),
            })
            .collect();
        if self.data.write().update_roles(server_id, roles) {
            self.author_roles.write().invalidate_server(server_id);
            debug!(%server_id, "updated roles and invalidated cached author assignments");
        } else {
            warn!(%server_id, "cannot update roles for unavailable client server registry entry");
        }
    }
}

fn with_default_roles(server: &ServerSummary, assigned: &[String], is_owner: bool) -> Vec<String> {
    let mut ids = assigned.to_vec();
    for role in &server.roles {
        if (role.kind == ServerRoleKind::Member || (is_owner && role.kind == ServerRoleKind::Owner))
            && !ids.contains(&role.role_id)
        {
            ids.push(role.role_id.clone());
        }
    }
    ids
}

#[derive(Default)]
struct RegistryData {
    servers: Vec<ServerSummary>,
    generation: u64,
}

impl RegistryData {
    fn mark_changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn replace_catalog(
        &mut self,
        generation: u64,
        servers: &[ServerSummary],
        author_roles: &mut AuthorRoleCache,
    ) -> bool {
        if self.generation != generation {
            return false;
        }
        for old in &self.servers {
            if servers
                .iter()
                .find(|new| new.id == old.id)
                .is_none_or(|new| new.roles != old.roles)
            {
                author_roles.invalidate_server(&old.id);
            }
        }
        self.servers = servers.to_vec();
        self.mark_changed();
        true
    }

    fn update_member_roles(&mut self, server_id: &str, role_ids: Vec<String>) -> bool {
        self.mark_changed();
        let Some(server) = self
            .servers
            .iter_mut()
            .find(|server| server.id == server_id)
        else {
            return false;
        };
        server.member_role_ids = role_ids;
        true
    }

    fn role_color(
        &self,
        server_id: &str,
        author_user_id: &str,
        author_roles: &AuthorRoleCache,
    ) -> Option<String> {
        let server = self.servers.iter().find(|server| server.id == server_id)?;
        if author_user_id == server_id {
            return None;
        }
        let assigned = author_roles.roles(server_id, author_user_id)?;
        server
            .roles
            .iter()
            .find(|role| assigned.contains(&role.role_id))
            .map(|role| role.color.clone())
    }

    fn name(&self, server_id: &str) -> Option<String> {
        self.servers
            .iter()
            .find(|server| server.id == server_id)
            .map(|server| server.name.clone())
    }

    fn update_roles(&mut self, server_id: &str, roles: Vec<ServerRoleSummary>) -> bool {
        self.mark_changed();
        let Some(server) = self
            .servers
            .iter_mut()
            .find(|server| server.id == server_id)
        else {
            return false;
        };
        server
            .member_role_ids
            .retain(|id| roles.iter().any(|role| &role.role_id == id));
        server.roles = roles;
        true
    }
}

#[cfg(test)]
mod tests;
