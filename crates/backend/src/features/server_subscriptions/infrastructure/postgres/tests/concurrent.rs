//! Конкурентные проверки Postgres-хранилища подписок сервера.
//!
//! Каждый тест создаёт отдельные сервер и пользователей, затем запускает
//! несколько операций параллельно и проверяет, что сериализация отслеживает
//! фактическое состояние базы данных.

use std::sync::Arc;

use super::super::{PostgresServerSubscriptionStore, ServerSubscriptionStore};
use super::{db_test_lock, dedicated_database, fixture_many};
use crate::features::server_subscriptions::domain::SubscriptionStatus;
use tokio::task::JoinHandle;

const PARALLEL_USERS: usize = 4;

/// Одновременные создание подписок от разных пользователей сериализуются
/// блокировкой строки сервера: каждый отчётный счёт повторно проверяется
/// относительно зафиксированных ранее изменений.
#[tokio::test]
#[ignore = "Нужна изолированная cheenhub_subscriptions_test с миграциями и CHEENHUB_TEST_DATABASE_URL"]
async fn concurrent_creates_report_final_active_count() {
    let _guard = db_test_lock().lock().await;
    let db = dedicated_database(10).await;
    let (server_id, user_ids) = fixture_many(&db, PARALLEL_USERS).await;
    let store = Arc::new(PostgresServerSubscriptionStore::new(db));

    let handles: Vec<JoinHandle<_>> = user_ids
        .iter()
        .map(|user_id| {
            let store = Arc::clone(&store);
            let user_id = *user_id;
            tokio::spawn(async move {
                let change = store
                    .create_active(server_id, user_id, 1_000, "RUB".to_owned())
                    .await?;
                Ok::<_, anyhow::Error>((user_id, change))
            })
        })
        .collect();

    let mut reported_counts = Vec::new();
    for handle in handles {
        let (user_id, change) = handle
            .await
            .expect("задача создания подписки завершилась")
            .expect("создание подписки должно пройти");
        assert_eq!(change.subscription.user_id, user_id);
        reported_counts.push(change.active_count);
    }

    reported_counts.sort_unstable();
    let expected: Vec<u32> = (1..=PARALLEL_USERS as u32).collect();
    assert_eq!(
        reported_counts, expected,
        "после сериализации создания отчётный счёт должен отражать число активных подписок на момент отчёта"
    );
    assert_eq!(
        store.count_active_subscriptions(&server_id).await.unwrap(),
        PARALLEL_USERS as u32
    );
}

/// Одновременные отмены подписок сериализуются блокировкой строки сервера и
/// каждый отчётный счёт отражает только зафиксированные откаты.
#[tokio::test]
#[ignore = "Нужна изолированная cheenhub_subscriptions_test с миграциями и CHEENHUB_TEST_DATABASE_URL"]
async fn concurrent_cancels_report_final_active_count() {
    let _guard = db_test_lock().lock().await;
    let db = dedicated_database(10).await;
    let (server_id, user_ids) = fixture_many(&db, PARALLEL_USERS).await;
    let store = Arc::new(PostgresServerSubscriptionStore::new(db));

    for user_id in &user_ids {
        store
            .create_active(server_id, *user_id, 1_000, "RUB".to_owned())
            .await
            .expect("создание активной подписки должно пройти");
    }

    let handles: Vec<JoinHandle<_>> = user_ids
        .iter()
        .map(|user_id| {
            let store = Arc::clone(&store);
            let user_id = *user_id;
            tokio::spawn(async move { store.cancel_active(&server_id, &user_id).await })
        })
        .collect();

    let mut reported_counts = Vec::new();
    for handle in handles {
        let change = handle
            .await
            .expect("задача отмены завершилась")
            .expect("отмена подписки должна пройти")
            .expect("подписка должна существовать и быть активной");
        assert_eq!(change.subscription.status, SubscriptionStatus::Canceled);
        reported_counts.push(change.active_count);
    }

    reported_counts.sort_unstable();
    let expected: Vec<u32> = (0..PARALLEL_USERS as u32).collect();
    assert_eq!(
        reported_counts, expected,
        "после сериализации отмены отчётный счёт должен отражать число оставшихся активных подписок"
    );
    assert_eq!(
        store.count_active_subscriptions(&server_id).await.unwrap(),
        0
    );
}

/// Одновременные повторные создания подписок после отмены не теряют
/// итоговое состояние сервера и сохраняют согласованность статусов.
#[tokio::test]
#[ignore = "Нужна изолированная cheenhub_subscriptions_test с миграциями и CHEENHUB_TEST_DATABASE_URL"]
async fn concurrent_recreate_restores_each_subscription() {
    let _guard = db_test_lock().lock().await;
    let db = dedicated_database(10).await;
    let (server_id, user_ids) = fixture_many(&db, PARALLEL_USERS).await;
    let store = Arc::new(PostgresServerSubscriptionStore::new(db));

    for user_id in &user_ids {
        store
            .create_active(server_id, *user_id, 1_000, "RUB".to_owned())
            .await
            .expect("создание активной подписки должно пройти");
    }

    let handles: Vec<JoinHandle<_>> = user_ids
        .iter()
        .map(|user_id| {
            let store = Arc::clone(&store);
            let user_id = *user_id;
            tokio::spawn(async move {
                let canceled = store
                    .cancel_active(&server_id, &user_id)
                    .await?
                    .expect("подписка должна существовать и быть активной");
                let recreated = store
                    .create_active(server_id, user_id, 1_000, "RUB".to_owned())
                    .await?;
                Ok::<_, anyhow::Error>((canceled, recreated))
            })
        })
        .collect();

    for handle in handles {
        let (canceled, recreated) = handle
            .await
            .expect("задача повторного создания завершилась")
            .expect("повторное создание подписки должно пройти");
        assert_eq!(recreated.subscription.status, SubscriptionStatus::Active);
        assert!(recreated.subscription.canceled_at.is_none());
        assert_ne!(
            canceled.subscription.id, recreated.subscription.id,
            "повторное создание должно создать новую строку подписки"
        );
        assert!(
            recreated.active_count >= 1,
            "в момент отчёта пользовательская подписка активна, счёт не может быть нулём"
        );
    }

    assert_eq!(
        store.count_active_subscriptions(&server_id).await.unwrap(),
        PARALLEL_USERS as u32
    );
}
