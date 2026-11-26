//! Интеграционные проверки Postgres-хранилища подписок сервера.

use crate::features::server_subscriptions::tests::support::{db_test_lock, dedicated_database};
use chrono::Utc;
use sea_orm::DbConn;
use uuid::Uuid;

use super::super::{PostgresServerSubscriptionStore, ServerSubscriptionStore};
use crate::features::auth::domain::RegistrationLegalAcceptance;
use crate::features::auth::infrastructure::{AuthStore, PostgresAuthStore};
use crate::features::server_subscriptions::domain::SubscriptionStatus;
use crate::features::servers::infrastructure::{PostgresServerStore, ServerStore};

mod concurrent;

fn legal_acceptance() -> RegistrationLegalAcceptance {
    RegistrationLegalAcceptance {
        acceptance_source: "registration".to_owned(),
        terms_version: "test".to_owned(),
        privacy_policy_version: "test".to_owned(),
        personal_data_consent_version: "test".to_owned(),
    }
}

/// Создаёт сервер и `count` пользователей для теста подписок.
pub(super) async fn fixture_many(database: &DbConn, count: usize) -> (Uuid, Vec<Uuid>) {
    let auth = PostgresAuthStore::new(database.clone());
    let servers = PostgresServerStore::new(database.clone());
    let mut user_ids = Vec::with_capacity(count);
    for index in 0..count {
        let nickname = format!("subscriptions_pg_owner_{index}");
        let email = format!("subscriptions-pg-owner-{index}@example.test");
        let user = auth
            .insert_user(
                nickname,
                email.clone(),
                email,
                None,
                legal_acceptance(),
                Utc::now(),
            )
            .await
            .expect("создание тестового пользователя");
        user_ids.push(user.id);
    }
    let server = servers
        .insert_server(&user_ids[0], "Subscriptions PostgreSQL Test".to_owned())
        .await
        .expect("создание тестового сервера");
    (server.id, user_ids)
}

async fn fixture(database: &DbConn) -> (Uuid, Uuid) {
    let (server_id, user_ids) = fixture_many(database, 1).await;
    (user_ids[0], server_id)
}

#[tokio::test]
#[ignore = "Нужна изолированная cheenhub_subscriptions_test с миграциями и CHEENHUB_TEST_DATABASE_URL"]
async fn full_lifecycle_via_postgres_store() {
    let _guard = db_test_lock().lock().await;
    let db = dedicated_database(10).await;
    let (user_id, server_id) = fixture(&db).await;
    let store = PostgresServerSubscriptionStore::new(db);

    let before = store.count_active_subscriptions(&server_id).await.unwrap();
    assert_eq!(before, 0);

    let created = store
        .create_active(server_id, user_id, 1_000, "RUB".to_owned())
        .await
        .expect("создание активной подписки должно пройти");

    assert_eq!(created.active_count, 1);
    assert_eq!(created.subscription.server_id, server_id);
    assert_eq!(created.subscription.user_id, user_id);
    assert_eq!(created.subscription.amount_cents, 1_000);
    assert_eq!(created.subscription.currency, "RUB");
    assert_eq!(created.subscription.status, SubscriptionStatus::Active);
    assert!(created.subscription.canceled_at.is_none());

    let after = store.count_active_subscriptions(&server_id).await.unwrap();
    assert_eq!(after, 1);

    let duplicate = store
        .create_active(server_id, user_id, 1_000, "RUB".to_owned())
        .await;
    assert!(
        duplicate.is_err(),
        "вторая активная подписка у этого пользователя отклоняется уникальным индексом"
    );

    assert_eq!(
        store.active_server_ids(&user_id).await.unwrap(),
        vec![server_id]
    );

    assert!(
        store
            .active_server_ids(&Uuid::new_v4())
            .await
            .unwrap()
            .is_empty()
    );

    let canceled = store
        .cancel_active(&server_id, &user_id)
        .await
        .unwrap()
        .expect("активная подписка должна отменяться");

    assert_eq!(canceled.active_count, 0);
    assert_eq!(canceled.subscription.id, created.subscription.id);
    assert_eq!(canceled.subscription.status, SubscriptionStatus::Canceled);
    assert!(canceled.subscription.canceled_at.is_some());

    let count = store.count_active_subscriptions(&server_id).await.unwrap();
    assert_eq!(count, 0);

    assert!(store.active_server_ids(&user_id).await.unwrap().is_empty());

    let second = store.cancel_active(&server_id, &user_id).await.unwrap();
    assert!(second.is_none());

    let recreated = store
        .create_active(server_id, user_id, 1_000, "RUB".to_owned())
        .await
        .expect("после отмены пользователь может создать новую активную подписку");
    assert_eq!(recreated.subscription.status, SubscriptionStatus::Active);
    assert!(recreated.subscription.canceled_at.is_none());

    let count = store.count_active_subscriptions(&server_id).await.unwrap();
    assert_eq!(count, 1);
}
