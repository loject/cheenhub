//! Оболочка роутера REST API.

use axum::{Router, http::StatusCode, routing::get};

use crate::features::{
    auth, host_settings, images, push_notifications, server_layout, server_subscriptions, servers,
    social,
};
use crate::realtime;
use crate::state::AppState;

/// Собирает роутер REST API.
///
/// Временные маршруты подписок сервера регистрируются только при явном
/// включении флага конфигурации, поэтому при выключенном флаге они не
/// попадают в роутер даже при прямом запросе.
pub(crate) fn router(enable_temporary_subscriptions_api: bool) -> Router<AppState> {
    Router::new()
        .nest("/auth", auth::routes())
        .nest("/images", images::routes())
        .nest("/host-settings", host_settings::routes())
        .nest("/push", push_notifications::routes())
        .nest("/friends", social::friend_routes())
        .nest("/privacy", social::privacy_routes())
        .nest("/direct", social::dm_routes())
        .nest("/direct-messages", social::dm_routes())
        .route("/realtime/ws", get(realtime::websocket::upgrade))
        .nest("/server-layout", server_layout::routes())
        .nest("/servers", servers::routes())
        .nest(
            "/servers",
            server_subscriptions::routes(enable_temporary_subscriptions_api),
        )
        .fallback(not_found)
}

/// Возвращает ответ по умолчанию для маршрутов, которые еще не реализованы.
pub(crate) async fn not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

#[cfg(test)]
mod tests;

/// Проверка готовности backend принимать новые соединения.
///
/// Возвращает 200, пока процесс обслуживает трафик, и 503 после перехода в
/// фазу завершения. Docker Compose и внешний балансировщик используют этот
/// маршрут, чтобы не отправлять новые подключения в завершающийся процесс.
pub(crate) async fn health() -> StatusCode {
    let lifecycle = crate::lifecycle::lifecycle();
    if lifecycle.is_draining() {
        return StatusCode::SERVICE_UNAVAILABLE;
    }

    StatusCode::OK
}
