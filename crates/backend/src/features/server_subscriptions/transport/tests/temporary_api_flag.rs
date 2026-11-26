//! Проверки обоих состояний флага CHEENHUB_ENABLE_TEMPORARY_SUBSCRIPTIONS_API
//! через реальный HTTP-роутер.

use std::net::SocketAddr;

use super::*;

/// Запускает реальный HTTP-роутер на случайном порту и возвращает его адрес с задачей.
async fn spawn_router(
    state: AppState,
    enable_temporary_subscriptions_api: bool,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = crate::http::router(state, enable_temporary_subscriptions_api);
    let handle = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (address, handle)
}

/// Читает JSON-тело ответа.
async fn json_body(response: reqwest::Response) -> serde_json::Value {
    response.json().await.unwrap()
}

fn subscription_body() -> serde_json::Value {
    serde_json::json!({ "amount_cents": 1_000 })
}

#[tokio::test]
async fn temporary_endpoints_are_unreachable_and_tier_survives_when_flag_is_off() {
    let (state, member, server) =
        member_fixture("flag_off_member", "flag-off-member@example.com").await;
    let (address, handle) = spawn_router(state, false).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{address}/api/servers/{}", server.id);

    let created_response = client
        .post(format!("{base}/subscriptions"))
        .header("Authorization", format!("Bearer {}", member.access_token))
        .json(&subscription_body())
        .send()
        .await
        .unwrap();
    assert_eq!(created_response.status(), reqwest::StatusCode::NOT_FOUND);
    assert!(created_response.headers().get("x-temporary").is_none());

    let cancel_response = client
        .delete(format!("{base}/subscriptions/me"))
        .header("Authorization", format!("Bearer {}", member.access_token))
        .send()
        .await
        .unwrap();
    assert_eq!(cancel_response.status(), reqwest::StatusCode::NOT_FOUND);
    assert!(cancel_response.headers().get("x-temporary").is_none());

    // Отказы не создают подписку: чтение уровня показывает нулевое количество.
    let tier_response = client
        .get(format!("{base}/tier"))
        .header("Authorization", format!("Bearer {}", member.access_token))
        .send()
        .await
        .unwrap();
    assert_eq!(tier_response.status(), reqwest::StatusCode::OK);
    assert!(tier_response.headers().get("x-temporary").is_none());
    let tier = json_body(tier_response).await;
    assert_eq!(tier["active_subscription_count"], serde_json::json!(0));

    handle.abort();
}

#[tokio::test]
async fn temporary_endpoints_work_with_temporary_header_when_flag_is_on() {
    let (state, member, server) =
        member_fixture("flag_on_member", "flag-on-member@example.com").await;
    let (address, handle) = spawn_router(state, true).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{address}/api/servers/{}", server.id);

    let tier_response = client
        .get(format!("{base}/tier"))
        .header("Authorization", format!("Bearer {}", member.access_token))
        .send()
        .await
        .unwrap();
    assert_eq!(tier_response.status(), reqwest::StatusCode::OK);
    assert!(tier_response.headers().get("x-temporary").is_none());
    let tier = json_body(tier_response).await;
    assert_eq!(tier["level"], serde_json::json!(0));

    let created_response = client
        .post(format!("{base}/subscriptions"))
        .header("Authorization", format!("Bearer {}", member.access_token))
        .header("Origin", "http://127.0.0.1:5173")
        .json(&subscription_body())
        .send()
        .await
        .unwrap();
    assert_eq!(created_response.status(), reqwest::StatusCode::OK);
    assert_eq!(
        created_response.headers()[reqwest::header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "http://127.0.0.1:5173"
    );
    assert_eq!(
        created_response.headers()[reqwest::header::ACCESS_CONTROL_EXPOSE_HEADERS],
        "x-temporary"
    );
    assert_eq!(
        created_response
            .headers()
            .get("x-temporary")
            .map(|value| value.to_str().unwrap()),
        Some("true")
    );
    let created = json_body(created_response).await;
    assert_eq!(created["level"], serde_json::json!(1));
    assert_eq!(created["active_subscription_count"], serde_json::json!(1));

    let cancel_response = client
        .delete(format!("{base}/subscriptions/me"))
        .header("Authorization", format!("Bearer {}", member.access_token))
        .send()
        .await
        .unwrap();
    assert_eq!(cancel_response.status(), reqwest::StatusCode::OK);
    assert_eq!(
        cancel_response
            .headers()
            .get("x-temporary")
            .map(|value| value.to_str().unwrap()),
        Some("true")
    );
    let cancelled = json_body(cancel_response).await;
    assert_eq!(cancelled["level"], serde_json::json!(0));
    assert_eq!(cancelled["active_subscription_count"], serde_json::json!(0));

    handle.abort();
}
