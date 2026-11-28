//! Контракты персональной организации серверов, независимые от транспорта и хранилища.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod operations;
mod reconciliation;

/// Максимальная длина названия папки в Unicode-символах после удаления пробелов.
pub const MAX_FOLDER_NAME_CHARS: usize = 64;

/// Максимальный размер исходного названия до нормализации, включая пробелы.
/// Ограничивает размер сохраняемого подтверждения операции.
pub const MAX_FOLDER_NAME_INPUT_BYTES: usize = 1024;

/// Максимальный размер сериализованных элементов пользовательской конфигурации в байтах.
pub const MAX_LAYOUT_BYTES: usize = 1024 * 1024;

/// Стабильная ссылка на сервер конкретного экземпляра CheenHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ServerRef {
    /// Постоянный идентификатор экземпляра backend, независимый от его адреса.
    pub instance_id: Uuid,
    /// Идентификатор сервера внутри экземпляра.
    pub server_id: Uuid,
}

/// Элемент персонального списка серверов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SidebarItem {
    /// Отдельный сервер вне папки.
    Server(ServerRef),
    /// Папка серверов без вложенных папок.
    Folder(ServerFolder),
}

/// Пользовательская папка с независимым идентификатором и внутренним порядком.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerFolder {
    /// Стабильный идентификатор папки.
    pub id: Uuid,
    /// Отображаемое название; совпадения с другими папками допустимы.
    pub name: String,
    /// Пользовательский цвет; None означает стандартный цвет интерфейса.
    pub color: Option<FolderColor>,
    /// Уникальные ссылки на серверы в порядке отображения.
    pub servers: Vec<ServerRef>,
}

/// Цвет папки в цветовом пространстве sRGB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderColor {
    /// Красная компонента от 0 до 255.
    pub red: u8,
    /// Зелёная компонента от 0 до 255.
    pub green: u8,
    /// Синяя компонента от 0 до 255.
    pub blue: u8,
}

impl SidebarItem {
    /// Возвращает серверы элемента в порядке отображения, независимо от типа элемента.
    pub fn servers(&self) -> &[ServerRef] {
        match self {
            Self::Server(server) => std::slice::from_ref(server),
            Self::Folder(folder) => &folder.servers,
        }
    }
}

/// Упорядоченная персональная конфигурация сайдбара.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidebarLayout {
    /// Подтверждённая сервером ревизия конфигурации.
    pub revision: u64,
    /// Элементы в порядке отображения.
    pub items: Vec<SidebarItem>,
}

/// Целевая позиция перемещения относительно стабильной ссылки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "anchor", rename_all = "snake_case")]
pub enum MovePosition {
    /// В начало списка.
    First,
    /// В конец списка.
    Last,
    /// Перед указанным сервером.
    Before(ServerRef),
    /// После указанного сервера.
    After(ServerRef),
    /// Перед папкой верхнего уровня.
    BeforeFolder(Uuid),
    /// После папки верхнего уровня.
    AfterFolder(Uuid),
    /// Внутрь существующей папки.
    IntoFolder {
        /// Папка назначения.
        folder_id: Uuid,
        /// Позиция внутри папки.
        position: FolderPosition,
    },
}

/// Позиция сервера внутри папки, без индексов, зависящих от ревизии.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "anchor", rename_all = "snake_case")]
pub enum FolderPosition {
    /// В начало папки.
    First,
    /// В конец папки.
    Last,
    /// Перед указанным сервером этой папки.
    Before(ServerRef),
    /// После указанного сервера этой папки.
    After(ServerRef),
}

/// Изменение персональной конфигурации.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LayoutOperation {
    /// Перемещение существующего сервера без изменения членства.
    MoveServer {
        /// Перемещаемый сервер.
        server: ServerRef,
        /// Новая позиция относительно остальных элементов.
        position: MovePosition,
    },
    /// Объединение минимум двух существующих серверов в новую папку.
    CreateFolder {
        /// UUID папки, создаваемый клиентом до первой отправки операции.
        folder_id: Uuid,
        /// Название новой папки.
        name: String,
        /// Сервер верхнего уровня, на месте которого появится папка.
        anchor: ServerRef,
        /// Уникальные серверы, которые требуется объединить, включая anchor.
        servers: Vec<ServerRef>,
    },
    /// Перемещение папки целиком без изменения её содержимого.
    MoveFolder {
        /// Перемещаемая папка.
        folder_id: Uuid,
        /// Новая позиция верхнего уровня; вложение в другую папку запрещено.
        position: MovePosition,
    },
    /// Изменение названия существующей папки.
    RenameFolder {
        /// Папка, которую требуется переименовать.
        folder_id: Uuid,
        /// Новое непустое название.
        name: String,
    },
    /// Изменение или сброс пользовательского цвета папки.
    SetFolderColor {
        /// Папка, цвет которой меняется.
        folder_id: Uuid,
        /// Цвет либо None для стандартного оформления.
        color: Option<FolderColor>,
    },
    /// Расформирование папки без изменения членства и внутреннего порядка серверов.
    DissolveFolder {
        /// Папка, которую необходимо расформировать.
        folder_id: Uuid,
    },
}

/// Запрос атомарного изменения подтверждённой конфигурации.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutOperationRequest {
    /// Стабильный идентификатор действия для идемпотентной доставки.
    pub operation_id: Uuid,
    /// Поколение backend, выдавшего исходный снимок.
    pub expected_generation: Uuid,
    /// Ревизия, на которой основано действие пользователя.
    pub expected_revision: u64,
    /// Запрошенное изменение.
    pub operation: LayoutOperation,
}

/// Снимок конфигурации с идентификатором обслуживающего экземпляра.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutSnapshot {
    /// Идентификатор backend, выдавшего снимок.
    pub instance_id: Uuid,
    /// Поколение процесса backend; меняется при его перезапуске.
    /// Старые кеши без этого поля остаются доступны только до сетевой синхронизации.
    #[serde(default)]
    pub generation: Uuid,
    /// Подтверждённая конфигурация.
    pub layout: SidebarLayout,
}

/// Результат обработки операции backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutOperationStatus {
    /// Изменение успешно сохранено.
    Applied,
    /// Действие уже было успешно сохранено ранее.
    AlreadyApplied,
    /// Ожидаемая ревизия устарела.
    Conflict,
    /// Действие неприменимо или использует занятый UUID с другими параметрами.
    Invalid,
}

/// Ответ на изменение конфигурации, включая конфликты ревизий.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutOperationResponse {
    /// Итог обработки действия.
    pub status: LayoutOperationStatus,
    /// Актуальный подтверждённый снимок.
    pub snapshot: LayoutSnapshot,
}

/// Причина невозможности применить действие к конфигурации.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutOperationError {
    /// Перемещаемый сервер отсутствует.
    MissingServer,
    /// Целевой сервер отсутствует.
    MissingAnchor,
    /// Сервер не может перемещаться относительно самого себя.
    SelfAnchor,
    /// Папка не существует.
    MissingFolder,
    /// UUID новой папки уже используется.
    DuplicateFolder,
    /// Для создания папки нужны минимум два различных сервера.
    InvalidFolderMembers,
    /// Название папки пустое после удаления пробельных символов.
    EmptyFolderName,
    /// Название содержит нулевой символ, недопустимый в постоянном хранилище.
    InvalidFolderName,
    /// Название папки превышает допустимую длину.
    FolderNameTooLong,
    /// Операция увеличивает конфигурацию сверх допустимого размера.
    LayoutTooLarge,
    /// Запрошено запрещённое вложение папки в другую папку.
    NestedFolder,
}

impl SidebarLayout {
    /// Находит папку по её стабильному идентификатору.
    pub fn folder(&self, id: Uuid) -> Option<&ServerFolder> {
        self.items.iter().find_map(|item| match item {
            SidebarItem::Folder(folder) if folder.id == id => Some(folder),
            _ => None,
        })
    }

    /// Проверяет присутствие ссылки среди всех отдельных серверов и папок.
    pub fn contains_server(&self, server: ServerRef) -> bool {
        self.items
            .iter()
            .any(|item| item.servers().contains(&server))
    }
}

#[cfg(test)]
mod tests;
