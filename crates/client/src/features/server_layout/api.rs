//! REST-клиент персональной конфигурации.

use crate::features::auth::api as auth;
use cheenhub_contracts::server_layout::{
    LayoutOperationRequest, LayoutOperationResponse, LayoutSnapshot,
};

pub(super) async fn load(user_id: uuid::Uuid) -> Result<LayoutSnapshot, String> {
    let token = auth::fresh_access_token_for_user(&user_id.to_string()).await?;
    let response = auth::get("/server-layout")
        .header("Authorization", &format!("Bearer {token}"))
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| "Не удалось загрузить порядок серверов.".to_owned())?;
    if !response.status().is_success() {
        return Err(auth::read_error(response).await);
    }
    response
        .json()
        .await
        .map_err(|_| "Не удалось прочитать порядок серверов.".to_owned())
}

/// Повторяет доставку одной операции при неопределённом результате HTTP-запроса.
/// Конфликты ревизий возвращаются вызывающему коду без транспортного повтора.
pub(super) async fn apply(
    user_id: uuid::Uuid,
    request: &LayoutOperationRequest,
) -> Result<LayoutOperationResponse, String> {
    let token = auth::fresh_access_token_for_user(&user_id.to_string()).await?;
    retry_delivery(
        request.operation_id,
        || send_operation(&token, request),
        crate::features::runtime::sleep_ms,
    )
    .await
}

const MAX_DELIVERY_RETRIES: usize = 2;

enum DeliveryError {
    Uncertain(String),
    Rejected(String),
}

async fn retry_delivery<F, Fut, W, Wait>(
    operation_id: uuid::Uuid,
    mut send: F,
    mut wait: W,
) -> Result<LayoutOperationResponse, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<LayoutOperationResponse, DeliveryError>>,
    W: FnMut(u32) -> Wait,
    Wait: std::future::Future<Output = ()>,
{
    for attempt in 0..=MAX_DELIVERY_RETRIES {
        match send().await {
            Ok(response) => return Ok(response),
            Err(DeliveryError::Rejected(error)) => return Err(error),
            Err(DeliveryError::Uncertain(error)) if attempt < MAX_DELIVERY_RETRIES => {
                let delay = 250 * (1 << attempt);
                dioxus::prelude::warn!(%operation_id, attempt, delay, %error, "retrying uncertain server layout delivery");
                wait(delay).await;
            }
            Err(DeliveryError::Uncertain(error)) => return Err(error),
        }
    }
    unreachable!()
}

async fn send_operation(
    token: &str,
    request: &LayoutOperationRequest,
) -> Result<LayoutOperationResponse, DeliveryError> {
    let response = auth::post("/server-layout")
        .header("Authorization", &format!("Bearer {token}"))
        .timeout(std::time::Duration::from_secs(15))
        .json(request)
        .send()
        .await
        .map_err(|_| {
            DeliveryError::Uncertain(
                "Не удалось подтвердить сохранение порядка серверов.".to_owned(),
            )
        })?;
    let status = response.status();
    if status.is_success() || matches!(status.as_u16(), 409 | 422) {
        return response.json().await.map_err(|_| {
            DeliveryError::Uncertain("Не удалось прочитать результат сохранения.".to_owned())
        });
    }
    let error = auth::read_error(response).await;
    if status.is_server_error() || status.as_u16() == 408 {
        Err(DeliveryError::Uncertain(error))
    } else {
        Err(DeliveryError::Rejected(error))
    }
}

#[cfg(test)]
mod tests;
