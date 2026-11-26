//! Проверки границы подписок с жизненным циклом аккаунта в PostgreSQL.

use super::*;
use crate::features::auth::infrastructure::PostgresAuthStore;
use crate::features::server_subscriptions::infrastructure::PostgresServerSubscriptionStore;
use crate::features::server_subscriptions::tests::support::{db_test_lock, dedicated_database};
use crate::features::servers::infrastructure::PostgresServerStore;

#[tokio::test]
#[ignore = "Нужна изолированная cheenhub_subscriptions_test и CHEENHUB_TEST_DATABASE_URL"]
async fn create_and_cancel_complete_with_one_database_connection() {
    let _guard = db_test_lock().lock().await;
    let database = dedicated_database(1).await;
    let mut state = state();
    state.auth_store = Arc::new(PostgresAuthStore::new(database.clone()));
    state.server_store = Arc::new(PostgresServerStore::new(database.clone()));
    state.subscription_store = Arc::new(PostgresServerSubscriptionStore::new(database));
    let owner = register_user(&state, "single_connection", "single@example.test").await;
    let owner_id = Uuid::parse_str(&owner.user.id).unwrap();
    let server = state
        .server_store
        .insert_server(&owner_id, "Single".into())
        .await
        .unwrap();

    let create = create_own_subscription(
        State(state.clone()),
        auth_headers(&owner.access_token),
        Path(server.id.to_string()),
        subscription_request(1_000, None),
    )
    .await;
    assert_eq!(create.status(), StatusCode::OK);
    let cancel = cancel_own_subscription(
        State(state.clone()),
        auth_headers(&owner.access_token),
        Path(server.id.to_string()),
    )
    .await;
    assert_eq!(cancel.status(), StatusCode::OK);
    assert_eq!(
        state
            .subscription_store
            .count_active_subscriptions(&server.id)
            .await
            .unwrap(),
        0
    );
}
