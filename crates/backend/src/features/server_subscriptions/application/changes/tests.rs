//! Проверки независимости записи и последовательной публикации качества.

use super::*;
use std::time::Duration;
use tokio::sync::Notify;

#[tokio::test]
async fn slow_publication_does_not_block_quality_writes_and_preserves_fifo() {
    let changes = ServerQualityChanges::default();
    let server = Uuid::new_v4();
    let resume = Arc::new(Notify::new());
    let started = Arc::new(Notify::new());
    let guard = changes.lock(server).await;
    let first = changes.enqueue(changes.try_reserve(server).unwrap(), {
        let resume = resume.clone();
        let started = started.clone();
        async move {
            started.notify_one();
            resume.notified().await;
            1
        }
    });
    drop(guard);
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();

    let guard = tokio::time::timeout(Duration::from_secs(1), changes.lock(server))
        .await
        .unwrap();
    let mut second = changes.enqueue(changes.try_reserve(server).unwrap(), async { 2 });
    drop(guard);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut second)
            .await
            .is_err()
    );
    let other = changes.enqueue(changes.try_reserve(Uuid::new_v4()).unwrap(), async { 3 });
    assert_eq!(other.await.unwrap(), 3);

    resume.notify_one();
    assert_eq!(first.await.unwrap(), 1);
    assert_eq!(second.await.unwrap(), 2);
}

#[tokio::test]
async fn full_server_queue_rejects_reservation_until_publication_finishes() {
    let changes = ServerQualityChanges::default();
    let server = Uuid::new_v4();
    let resume = Arc::new(Notify::new());
    let guard = changes.lock(server).await;
    let first = changes.enqueue(changes.try_reserve(server).unwrap(), {
        let resume = resume.clone();
        async move { resume.notified().await }
    });
    let mut queued = Vec::new();
    for _ in 1..MAX_PUBLICATIONS_PER_SERVER {
        queued.push(changes.enqueue(changes.try_reserve(server).unwrap(), async {}));
    }
    drop(guard);

    assert!(changes.try_reserve(server).is_err());
    let other = changes.try_reserve(Uuid::new_v4()).unwrap();
    drop(other);

    resume.notify_one();
    tokio::time::timeout(Duration::from_secs(2), async {
        first.await.unwrap();
        for task in queued {
            task.await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(changes.try_reserve(server).is_ok());
}

#[test]
fn global_capacity_is_bounded_and_abandoned_reservations_release_slots() {
    let changes = ServerQualityChanges::default();
    let server = Uuid::new_v4();
    let mut slots = (0..MAX_PUBLICATIONS_PER_SERVER)
        .map(|_| changes.try_reserve(server).unwrap())
        .collect::<Vec<_>>();
    assert!(changes.try_reserve(server).is_err());
    for _ in MAX_PUBLICATIONS_PER_SERVER..MAX_PUBLICATIONS_TOTAL {
        slots.push(changes.try_reserve(Uuid::new_v4()).unwrap());
    }
    assert!(changes.try_reserve(Uuid::new_v4()).is_err());

    slots.pop();
    assert!(changes.try_reserve(Uuid::new_v4()).is_ok());
    drop(slots);
    assert!(changes.try_reserve(server).is_ok());
}

#[test]
fn user_capacity_is_shared_across_servers_and_system_reserve_is_independent() {
    let changes = ServerQualityChanges::default();
    let user = Uuid::new_v4();
    let server = Uuid::new_v4();
    let mut slots = (0..MAX_PUBLICATIONS_PER_USER)
        .map(|_| changes.try_reserve_user(Uuid::new_v4(), user).unwrap())
        .collect::<Vec<_>>();

    assert!(changes.try_reserve_user(server, user).is_err());
    assert!(changes.try_reserve_user(server, Uuid::new_v4()).is_ok());
    slots.pop();
    assert!(changes.try_reserve_user(server, user).is_ok());

    let full = (0..MAX_PUBLICATIONS_TOTAL - slots.len())
        .map(|_| changes.try_reserve(Uuid::new_v4()).unwrap())
        .collect::<Vec<_>>();
    assert!(changes.try_reserve(server).is_err());
    assert!(changes.try_reserve_system(server).is_ok());
    drop(full);
}
