//! Просмотр сохранённого списка серверов и папок без сетевой авторизации.

use super::offline_catalog::OfflineCatalog;
use dioxus::prelude::*;

fn matches_expected_user(cached: uuid::Uuid, expected: Option<&str>) -> bool {
    expected.is_none_or(|expected| uuid::Uuid::parse_str(expected).ok() == Some(cached))
}

#[cfg(test)]
mod tests;

/// Показывает ранее подтверждённый каталог только для сохранённой локальной сессии.
#[component]
pub(crate) fn OfflineServerList(
    /// Компактное отображение внутри узкой панели серверов без дополнительных отступов.
    #[props(default)]
    compact: bool,
    /// Владелец активной оболочки, если профиль уже загружен.
    expected_user_id: Option<String>,
    /// Повторная загрузка профиля также обновляет сохранённое представление.
    #[props(default)]
    refresh_attempt: u32,
) -> Element {
    let cached_user = crate::features::auth::offline_identity::cached_user_id()
        .filter(|id| matches_expected_user(*id, expected_user_id.as_deref()));
    rsx! {
        if let Some(user_id) = cached_user {
            OfflineCatalog { key: "{user_id}", user_id, compact, refresh_attempt }
        }
    }
}
