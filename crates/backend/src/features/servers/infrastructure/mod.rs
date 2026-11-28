//! Инфраструктурный слой серверов.

mod entities;
mod in_memory;
mod in_memory_deletion;
mod in_memory_invites;
mod in_memory_members;
mod in_memory_roles;
mod in_memory_rooms;
mod in_memory_system_accounts;
mod postgres;
mod postgres_conversions;
mod postgres_deletion;
mod postgres_invites;
mod postgres_members;
mod postgres_roles;
mod postgres_rooms;
mod postgres_system_accounts;

use async_trait::async_trait;
use cheenhub_contracts::rest::ServerRoomKind;
use chrono::Utc;
use sea_orm::{ConnectionTrait, EntityTrait, QuerySelect, sea_query::LockType};
use uuid::Uuid;

use crate::features::servers::domain::{
    Server, ServerAccess, ServerInvite, ServerInviteUse, ServerMember, ServerMemberExclusion,
    ServerRole, ServerRoom, ServerRoomWriteAccess, ServerSystemAccount,
};

pub(crate) use in_memory::InMemoryServerStore;
pub(crate) use postgres::PostgresServerStore;

/// Результат атомарной попытки принять приглашение сервера.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AcceptInviteOutcome {
    /// Пользователь добавлен, использование приглашения записано.
    Accepted,
    /// Пользователь уже является активным участником сервера.
    AlreadyMember,
    /// Приглашение не существует.
    NotFound,
    /// Срок действия приглашения истёк.
    Expired,
    /// Приглашение было отозвано.
    Revoked,
    /// Лимит использований приглашения исчерпан.
    Exhausted,
    /// Действует временное исключение до указанного момента.
    Excluded(chrono::DateTime<Utc>),
}

/// Граница хранилища серверов.
#[async_trait]
pub(crate) trait ServerStore: Send + Sync {
    /// Атомарно создаёт сервер, системный аккаунт, членство владельца и начальную комнату.
    ///
    /// Начальная комната поддерживает текст и голос, участники могут в ней писать.
    async fn create_server(
        &self,
        owner_user_id: &Uuid,
        name: String,
        initial_room_name: String,
    ) -> anyhow::Result<Server>;

    /// Вставляет сервер и его системный аккаунт для тестов с собственными комнатами и членством.
    #[cfg(test)]
    async fn insert_server(&self, owner_user_id: &Uuid, name: String) -> anyhow::Result<Server>;

    /// Считает все серверы хоста без ограничения по владельцу.
    async fn count_servers(&self) -> anyhow::Result<u64>;

    /// Возвращает серверы, доступные пользователю.
    async fn list_servers(&self, user_id: &Uuid) -> anyhow::Result<Vec<ServerAccess>>;

    /// Находит сервер, принадлежащий пользователю.
    async fn find_owned_server(
        &self,
        server_id: &Uuid,
        owner_user_id: &Uuid,
    ) -> anyhow::Result<Option<Server>>;

    /// Обновляет имя сервера, принадлежащего пользователю.
    async fn update_server_name(
        &self,
        server_id: &Uuid,
        owner_user_id: &Uuid,
        name: String,
    ) -> anyhow::Result<Option<Server>>;

    /// Возвращает системный профиль сервера для его владельца.
    async fn find_server_system_account(
        &self,
        server_id: &Uuid,
        owner_user_id: &Uuid,
    ) -> anyhow::Result<Option<ServerSystemAccount>>;

    /// Возвращает системный профиль по UUID сервера после проверки доступа в вызывающем use case.
    async fn find_system_account_for_server(
        &self,
        server_id: &Uuid,
    ) -> anyhow::Result<Option<ServerSystemAccount>>;

    /// Обновляет отображаемое имя системного аккаунта, не затрагивая название сервера.
    async fn update_server_system_account_nickname(
        &self,
        server_id: &Uuid,
        owner_user_id: &Uuid,
        nickname: String,
    ) -> anyhow::Result<Option<ServerSystemAccount>>;

    /// Обновляет изображение аватара сервера, принадлежащего пользователю.
    async fn update_server_avatar_image_id(
        &self,
        server_id: &Uuid,
        owner_user_id: &Uuid,
        avatar_image_id: Uuid,
    ) -> anyhow::Result<Option<Server>>;

    /// Обновляет целевой битрейт Opus-аудио сервера, принадлежащего пользователю.
    async fn update_server_audio_bitrate(
        &self,
        server_id: &Uuid,
        owner_user_id: &Uuid,
        audio_bitrate_bps: u32,
    ) -> anyhow::Result<Option<Server>>;

    /// Удаляет сервер вместе со всеми связанными данными, если он принадлежит пользователю.
    ///
    /// Проверка владельца выполняется внутри запроса, поэтому удалить чужой сервер
    /// невозможно даже при подделке идентификатора. Возвращает UUID владельца и активных
    /// участников на момент удаления, либо None, если сервера с таким владельцем нет.
    async fn delete_owned_server(
        &self,
        server_id: &Uuid,
        owner_user_id: &Uuid,
    ) -> anyhow::Result<Option<Vec<Uuid>>>;

    /// Вставляет новое приглашение сервера.
    async fn insert_server_invite(
        &self,
        server_id: &Uuid,
        creator_user_id: &Uuid,
        max_uses: Option<u32>,
        expires_at: Option<chrono::DateTime<Utc>>,
    ) -> anyhow::Result<ServerInvite>;

    /// Находит приглашение сервера по коду.
    async fn find_server_invite(&self, code: &Uuid) -> anyhow::Result<Option<ServerInvite>>;

    /// Возвращает приглашения сервера в порядке от новых к старым.
    async fn list_server_invites(&self, server_id: &Uuid) -> anyhow::Result<Vec<ServerInvite>>;

    /// Возвращает приглашения сервера, созданные конкретным пользователем и ещё не удалённые,
    /// в порядке от новых к старым.
    async fn list_server_invites_by_creator(
        &self,
        server_id: &Uuid,
        creator_user_id: &Uuid,
    ) -> anyhow::Result<Vec<ServerInvite>>;

    /// Помечает приглашение сервера, созданное конкретным пользователем, как удалённое.
    ///
    /// Приглашение перестаёт действовать, но остаётся вместе со своими использованиями,
    /// чтобы сохранить возможность определить, по какой ссылке пришёл участник.
    async fn soft_delete_server_invite_created_by(
        &self,
        server_id: &Uuid,
        invite_id: &Uuid,
        creator_user_id: &Uuid,
        deleted_at: chrono::DateTime<Utc>,
    ) -> anyhow::Result<Option<ServerInvite>>;

    /// Возвращает успешные использования приглашений для идентификаторов приглашений в порядке от новых к старым.
    async fn list_server_invite_uses(
        &self,
        invite_ids: &[Uuid],
    ) -> anyhow::Result<Vec<ServerInviteUse>>;

    /// Помечает приглашение сервера как отозванное.
    async fn revoke_server_invite(
        &self,
        server_id: &Uuid,
        invite_id: &Uuid,
    ) -> anyhow::Result<Option<ServerInvite>>;

    /// Находит сервер по идентификатору.
    async fn find_server(&self, server_id: &Uuid) -> anyhow::Result<Option<Server>>;

    /// Вставляет новую активную строку участника сервера для тестов.
    #[cfg(test)]
    async fn insert_server_member(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
    ) -> anyhow::Result<ServerMember>;

    /// Находит активную строку участника сервера.
    async fn find_active_server_member(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
    ) -> anyhow::Result<Option<ServerMember>>;

    /// Возвращает активных участников сервера в порядке присоединения от старых к новым.
    async fn list_active_server_members(
        &self,
        server_id: &Uuid,
    ) -> anyhow::Result<Vec<ServerMember>>;

    /// Помечает активное участие в сервере как завершенное.
    async fn leave_server(&self, server_id: &Uuid, user_id: &Uuid) -> anyhow::Result<()>;

    /// Атомарно завершает активное членство и устанавливает временное исключение.
    /// Возвращает false, если активное членство уже отсутствует.
    async fn exclude_server_member(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
        initiator_user_id: &Uuid,
        expires_at: chrono::DateTime<Utc>,
    ) -> anyhow::Result<bool>;

    /// Находит активное исключение участника сервера.
    async fn find_active_server_member_exclusion(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
        now: chrono::DateTime<Utc>,
    ) -> anyhow::Result<Option<ServerMemberExclusion>>;

    /// Считает успешные использования приглашения.
    async fn count_server_invite_uses(&self, invite_id: &Uuid) -> anyhow::Result<u32>;

    /// Атомарно проверяет приглашение и записывает членство вместе с использованием.
    async fn accept_server_invite(
        &self,
        invite_id: &Uuid,
        user_id: &Uuid,
        now: chrono::DateTime<Utc>,
    ) -> anyhow::Result<AcceptInviteOutcome>;

    /// Вставляет новую комнату сервера.
    async fn insert_server_room(
        &self,
        server_id: &Uuid,
        name: String,
        kind: ServerRoomKind,
        write_access: ServerRoomWriteAccess,
    ) -> anyhow::Result<ServerRoom>;

    /// Возвращает комнаты сервера в порядке отображения.
    async fn list_server_rooms(&self, server_id: &Uuid) -> anyhow::Result<Vec<ServerRoom>>;

    /// Находит комнату, принадлежащую серверу.
    async fn find_server_room(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
    ) -> anyhow::Result<Option<ServerRoom>>;

    /// Обновляет комнату, принадлежащую серверу.
    async fn update_server_room(
        &self,
        server_id: &Uuid,
        room_id: &Uuid,
        name: String,
        kind: ServerRoomKind,
        write_access: ServerRoomWriteAccess,
    ) -> anyhow::Result<Option<ServerRoom>>;

    /// Удаляет комнату, принадлежащую серверу.
    async fn delete_server_room(&self, server_id: &Uuid, room_id: &Uuid) -> anyhow::Result<()>;

    /// Считает комнаты, принадлежащие серверу.
    async fn count_server_rooms(&self, server_id: &Uuid) -> anyhow::Result<u32>;

    /// Считает комнаты всех серверов хоста.
    async fn count_all_rooms(&self) -> anyhow::Result<u64>;

    /// Возвращает роли сервера в порядке отображения.
    async fn list_server_roles(&self, server_id: &Uuid) -> anyhow::Result<Vec<ServerRole>>;

    /// Заменяет все роли сервера.
    async fn replace_server_roles(
        &self,
        server_id: &Uuid,
        roles: Vec<ServerRole>,
    ) -> anyhow::Result<Vec<ServerRole>>;

    /// Возвращает все назначения ролей (user_id, role_id) для сервера.
    async fn list_server_member_roles(&self, server_id: &Uuid)
    -> anyhow::Result<Vec<(Uuid, Uuid)>>;

    /// Возвращает назначения только запрошенных активных участников сервера.
    /// Включает участников без пользовательских ролей с пустым списком.
    async fn active_member_role_ids_for_users(
        &self,
        server_id: &Uuid,
        user_ids: &[Uuid],
    ) -> anyhow::Result<std::collections::HashMap<Uuid, Vec<Uuid>>>;

    /// Назначает пользовательскую роль участнику сервера. Идемпотентно.
    async fn assign_server_member_role(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
        role_id: &Uuid,
        granted_by_user_id: &Uuid,
    ) -> anyhow::Result<()>;

    /// Отзывает пользовательскую роль у участника сервера.
    async fn revoke_server_member_role(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
        role_id: &Uuid,
    ) -> anyhow::Result<()>;
}

/// Захватывает исключительную блокировку строки сервера внутри текущей транзакции.
///
/// Исключает одновременную модификацию подписок одного сервера конкурирующими
/// транзакциями: до конца захваченной блокировки ни одна другая транзакция не
/// может изменить эту строку сервера. Возвращает `true`, если строка сервера
/// существует и была заблокирована.
///
/// Блокируется только строка данного сервера: изменения других серверов, а
/// также чтение других ресурсов, этой блокировкой не зависят.
pub(crate) async fn lock_server_row_for_update(
    database: &impl ConnectionTrait,
    server_id: Uuid,
) -> anyhow::Result<bool> {
    let locked = entities::servers::Entity::find_by_id(server_id)
        .lock(LockType::Update)
        .one(database)
        .await?
        .is_some();
    Ok(locked)
}
