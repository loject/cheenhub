//! Ошибки функции подписок сервера.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use cheenhub_contracts::rest::ApiError;

/// Ошибки потоков подписок сервера.
#[derive(Debug)]
pub(crate) enum SubscriptionError {
    /// Запрос невалиден.
    BadRequest(String),
    /// Ресурс сервера не доступен или скрыт.
    NotFound(String),
    /// Учётные данные или токен недействительны.
    Unauthorized(String),
    /// Конфликт состояний запроса.
    Conflict(String),
    /// Внутренняя ошибка инфраструктуры.
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for SubscriptionError {
    fn from(error: anyhow::Error) -> Self {
        Self::Internal(error)
    }
}

impl IntoResponse for SubscriptionError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, "bad_request", message),
            Self::NotFound(message) => (StatusCode::NOT_FOUND, "not_found", message),
            Self::Unauthorized(message) => (StatusCode::UNAUTHORIZED, "unauthorized", message),
            Self::Conflict(message) => (StatusCode::CONFLICT, "conflict", message),
            Self::Internal(error) => {
                tracing::error!(%error, "server subscription request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "Не удалось выполнить запрос. Попробуй еще раз.".to_owned(),
                )
            }
        };

        (
            status,
            Json(ApiError {
                code: code.to_owned(),
                message,
            }),
        )
            .into_response()
    }
}
