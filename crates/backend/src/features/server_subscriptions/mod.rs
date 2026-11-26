//! Функция управления подписками сервера.

pub(crate) mod application;
pub(crate) mod domain;
pub(crate) mod error;
pub(crate) mod infrastructure;
pub(crate) mod realtime;
mod transport;

use axum::{
    Router,
    http::HeaderName,
    routing::{delete, get, post},
};

use crate::state::AppState;

/// Заголовок ответов временных маршрутов подписок.
pub(crate) const TEMPORARY_API_HEADER: HeaderName = HeaderName::from_static("x-temporary");

/// Собирает REST-маршруты подписок сервера.
///
/// Временные эндпоинты создания и отмены подписок регистрируются только при
/// явном включении флага конфигурации: без него остаётся только чтение уровня
/// сервера. Так временные маршруты недоступны даже на уровне сборки роутера.
pub(crate) fn routes(enable_temporary_subscriptions_api: bool) -> Router<AppState> {
    let router = Router::new().route("/{server_id}/tier", get(transport::handlers::get_tier));

    if !enable_temporary_subscriptions_api {
        return router;
    }

    router
        .route(
            "/{server_id}/subscriptions",
            post(transport::handlers::create_own_subscription),
        )
        .route(
            "/{server_id}/subscriptions/me",
            delete(transport::handlers::cancel_own_subscription),
        )
}

#[cfg(test)]
mod tests;
