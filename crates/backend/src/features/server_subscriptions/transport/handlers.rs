//! HTTP-обработчики подписок сервера.

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use cheenhub_contracts::ServerTierResponse;
use cheenhub_contracts::rest::CreateServerSubscriptionRequest;
use uuid::Uuid;

use crate::features::auth::application::require_current_user;
use crate::features::auth::error::AuthError;
use crate::features::server_subscriptions::application;
use crate::features::server_subscriptions::error::SubscriptionError;
use crate::features::servers::application::user_has_server_access;
use crate::state::AppState;

/// Возвращает уровень сервера и лимиты качества для участника или владельца.
pub(crate) async fn get_tier(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(server_id): Path<String>,
) -> Result<Json<ServerTierResponse>, SubscriptionError> {
    let token = bearer_token(&headers)?;
    let (user, _session_id) = require_current_user(&state, token)
        .await
        .map_err(map_auth_error)?;
    let server_id = Uuid::parse_str(&server_id)
        .map_err(|_| SubscriptionError::BadRequest("Сервер не найден.".to_owned()))?;

    if !user_has_server_access(&state, &user.id, &server_id)
        .await
        .map_err(SubscriptionError::Internal)?
    {
        return Err(SubscriptionError::NotFound("Сервер не найден.".to_owned()));
    }

    let tier = application::tier_for_server(&state, &server_id).await?;

    Ok(Json(tier))
}

/// Извлекает Bearer-токен из заголовка Authorization.
fn bearer_token(headers: &HeaderMap) -> Result<&str, SubscriptionError> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| SubscriptionError::Unauthorized("Войди, чтобы продолжить.".to_owned()))?;

    value
        .strip_prefix("Bearer ")
        .filter(|token| !token.is_empty())
        .ok_or_else(|| SubscriptionError::Unauthorized("Войди, чтобы продолжить.".to_owned()))
}

/// Маппит ошибку аутентификации в ошибку подписок сервера.
fn map_auth_error(error: AuthError) -> SubscriptionError {
    match error {
        AuthError::BadRequest(message) | AuthError::Unauthorized(message) => {
            SubscriptionError::Unauthorized(message)
        }
        AuthError::RefreshRejected { message, .. }
        | AuthError::RefreshRotationInProgress(message) => SubscriptionError::Unauthorized(message),
        AuthError::Conflict(message) | AuthError::RateLimited(message) => {
            SubscriptionError::BadRequest(message)
        }
        AuthError::Misconfigured { message, .. } => {
            SubscriptionError::Internal(anyhow::anyhow!(message))
        }
        AuthError::Internal(error) => SubscriptionError::Internal(error),
    }
}

/// Создает активную подписку сервера.
pub(crate) async fn create_own_subscription(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(server_id): Path<String>,
    body: Result<Json<CreateServerSubscriptionRequest>, JsonRejection>,
) -> Response {
    // TEMP: временный REST-эндпоинт подписок сервера до появления настоящего realtime-потока.
    // Временный заголовок обязан присутствовать в любом ответе, включая отказы валидации
    // тела запроса, поэтому ошибки десериализации не отдаём в виде сырых rejection.
    let request = match body {
        Ok(Json(request)) => request,
        Err(_) => {
            return with_temporary_header(
                SubscriptionError::BadRequest("Невалидный запрос.".to_owned()).into_response(),
            );
        }
    };
    let result: Result<ServerTierResponse, SubscriptionError> = async {
        let token = bearer_token(&headers)?;
        application::create_own_subscription(&state, token, server_id, request).await
    }
    .await;

    match result {
        Ok(tier) => temporary_response(tier),
        Err(error) => with_temporary_header(error.into_response()),
    }
}

/// Отменяет активную подписку сервера.
pub(crate) async fn cancel_own_subscription(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(server_id): Path<String>,
) -> Response {
    // TEMP: временный REST-эндпоинт подписок сервера до появления настоящего realtime-потока.
    let result: Result<ServerTierResponse, SubscriptionError> = async {
        let token = bearer_token(&headers)?;
        application::cancel_own_subscription(&state, token, server_id).await
    }
    .await;

    match result {
        Ok(tier) => temporary_response(tier),
        Err(error) => with_temporary_header(error.into_response()),
    }
}

/// Собирает ответ подписки с заголовком X-Temporary: true для временного REST-эндпоинта.
fn temporary_response(tier: ServerTierResponse) -> Response {
    (
        [(
            crate::features::server_subscriptions::TEMPORARY_API_HEADER,
            axum::http::HeaderValue::from_static("true"),
        )],
        Json(tier),
    )
        .into_response()
}

/// Приписывает временный заголовок ответу об ошибке временного REST-эндпоинта.
fn with_temporary_header(mut response: Response) -> Response {
    response.headers_mut().insert(
        crate::features::server_subscriptions::TEMPORARY_API_HEADER,
        axum::http::HeaderValue::from_static("true"),
    );
    response
}
