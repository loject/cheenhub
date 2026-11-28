//! REST-адаптер персональной организации серверов.

use super::application;
use crate::features::auth::error::AuthError;
use crate::state::AppState;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use cheenhub_contracts::server_layout::{
    LayoutOperationRequest, LayoutOperationResponse, LayoutSnapshot,
};

/// Маршруты загрузки и атомарного изменения персональной конфигурации.
pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/", get(load).post(update))
}

fn token(headers: &HeaderMap) -> Result<&str, AuthError> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AuthError::Unauthorized("Войди, чтобы продолжить.".to_owned()))
}

async fn load(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<LayoutSnapshot>, AuthError> {
    let (snapshot, _) = application::process(&state, token(&headers)?, None).await?;
    Ok(Json(snapshot))
}

async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<LayoutOperationRequest>,
) -> Result<(StatusCode, Json<LayoutOperationResponse>), AuthError> {
    use cheenhub_contracts::server_layout::LayoutOperationStatus;
    let (snapshot, status) = application::process(&state, token(&headers)?, Some(&request)).await?;
    let status = status
        .ok_or_else(|| AuthError::Internal(anyhow::anyhow!("missing layout operation status")))?;
    let code = match status {
        LayoutOperationStatus::Applied | LayoutOperationStatus::AlreadyApplied => StatusCode::OK,
        LayoutOperationStatus::Conflict => StatusCode::CONFLICT,
        LayoutOperationStatus::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
    };
    Ok((code, Json(LayoutOperationResponse { status, snapshot })))
}
