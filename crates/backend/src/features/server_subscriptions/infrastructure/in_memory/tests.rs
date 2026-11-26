//! Проверки in-memory хранилища подписок сервера.

use uuid::Uuid;

use crate::features::server_subscriptions::domain::SubscriptionStatus;
use crate::features::server_subscriptions::infrastructure::ServerSubscriptionStore;

use super::InMemoryServerSubscriptionStore;

#[tokio::test]
async fn empty_server_reports_zero_active_subscriptions() {
    let store = InMemoryServerSubscriptionStore::default();
    let server_id = Uuid::new_v4();

    let count = store.count_active_subscriptions(&server_id).await.unwrap();

    assert_eq!(count, 0);
}

#[tokio::test]
async fn create_active_persists_subscription_and_rejects_duplicate() {
    let store = InMemoryServerSubscriptionStore::default();
    let server_id = Uuid::new_v4();
    let user_id = Uuid::new_v4();

    let created = store
        .create_active(server_id, user_id, 1_000, "RUB".to_owned())
        .await
        .expect("создание подписки должно пройти");

    assert_eq!(created.active_count, 1);
    assert_eq!(created.subscription.server_id, server_id);
    assert_eq!(created.subscription.user_id, user_id);
    assert_eq!(created.subscription.status, SubscriptionStatus::Active);
    assert_eq!(created.subscription.canceled_at, None);
    assert_eq!(
        store.count_active_subscriptions(&server_id).await.unwrap(),
        1
    );

    let duplicate = store
        .create_active(server_id, user_id, 1_000, "RUB".to_owned())
        .await;
    assert!(
        duplicate.is_err(),
        "второе создание активной подписки у этого пользователя не должно проходить"
    );

    let other_user = store
        .create_active(server_id, Uuid::new_v4(), 1_000, "RUB".to_owned())
        .await;
    assert!(
        other_user.is_ok(),
        "подписки разных пользователей на один сервер разрешены"
    );
}

#[tokio::test]
async fn active_server_ids_are_scoped_to_user() {
    let store = InMemoryServerSubscriptionStore::default();
    let server_id = Uuid::new_v4();
    let user_id = Uuid::new_v4();

    store
        .create_active(server_id, user_id, 500, "RUB".to_owned())
        .await
        .unwrap();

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
}

#[tokio::test]
async fn cancel_active_clears_count_keeps_canceled_row_and_returns_none_second_time() {
    let store = InMemoryServerSubscriptionStore::default();
    let server_id = Uuid::new_v4();
    let user_id = Uuid::new_v4();

    let created = store
        .create_active(server_id, user_id, 1_000, "RUB".to_owned())
        .await
        .unwrap();

    let canceled = store
        .cancel_active(&server_id, &user_id)
        .await
        .unwrap()
        .expect("активная подписка должна отменяться");

    assert_eq!(canceled.active_count, 0);
    assert_eq!(canceled.subscription.id, created.subscription.id);
    assert_eq!(canceled.subscription.status, SubscriptionStatus::Canceled);
    assert!(canceled.subscription.canceled_at.is_some());
    assert_eq!(
        store.count_active_subscriptions(&server_id).await.unwrap(),
        0
    );

    assert!(store.active_server_ids(&user_id).await.unwrap().is_empty());

    let second_cancel = store.cancel_active(&server_id, &user_id).await.unwrap();
    assert!(second_cancel.is_none());

    let recreated = store
        .create_active(server_id, user_id, 1_000, "RUB".to_owned())
        .await;
    assert!(
        recreated.is_ok(),
        "после отмены пользователь может создать новую активную подписку"
    );
}

#[tokio::test]
async fn cancel_active_for_unknown_server_returns_none() {
    let store = InMemoryServerSubscriptionStore::default();

    let result = store
        .cancel_active(&Uuid::new_v4(), &Uuid::new_v4())
        .await
        .unwrap();

    assert!(result.is_none());
}
