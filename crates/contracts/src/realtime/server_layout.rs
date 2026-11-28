//! Виды сообщений подписки на персональную организацию серверов.

use serde::{Deserialize, Serialize};

/// Контракт realtime-потока персональной конфигурации.
///
/// Имена видов уникальны среди всех модулей realtime. Событие изменения
/// содержит подтверждённый LayoutSnapshot или заменяется сигналом обновления через REST.
/// Событие членства требует перечитать каталог.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerLayoutKind {
    /// Регистрирует постоянный поток текущего пользователя.
    ServerLayoutSubscribe,
    /// Подтверждает готовность потока; после ответа клиент загружает снимок.
    ServerLayoutReady,
    /// Передаёт актуальную подтверждённую конфигурацию.
    ServerLayoutChanged,
    /// Требует загрузить конфигурацию через REST, если полный снимок слишком велик для realtime.
    ServerLayoutInvalidated,
    /// Уведомляет об изменении доступного пользователю каталога серверов.
    ServerLayoutMembershipChanged,
}
