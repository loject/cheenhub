//! Проверяет очистку истории в изолированной PostgreSQL с применёнными миграциями.

use super::super::{LayoutStore, RECEIPT_RETENTION, entities::receipt};
use crate::features::auth::{
    domain::RegistrationLegalAcceptance,
    infrastructure::{AuthStore, PostgresAuthStore},
};
use cheenhub_contracts::server_layout::{
    LayoutOperation, LayoutOperationRequest, LayoutOperationStatus, MovePosition, ServerRef,
};
use chrono::Duration;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, IntoActiveModel, Set};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use uuid::Uuid;

async fn test_user(db: &DatabaseConnection) -> Uuid {
    let id = Uuid::new_v4().simple().to_string();
    let nickname = format!("layout_{}", &id[..16]);
    let email = format!("{id}@example.test");
    PostgresAuthStore::new(db.clone())
        .insert_user(
            nickname,
            email.clone(),
            email,
            None,
            RegistrationLegalAcceptance {
                acceptance_source: "registration".into(),
                terms_version: "test".into(),
                privacy_policy_version: "test".into(),
                personal_data_consent_version: "test".into(),
            },
            Utc::now(),
        )
        .await
        .unwrap()
        .id
}

async fn database() -> DatabaseConnection {
    let url = std::env::var("CHEENHUB_LAYOUT_TEST_DATABASE_URL")
        .expect("нужна отдельная тестовая PostgreSQL-база");
    assert_eq!(
        url::Url::parse(&url).unwrap().path(),
        "/cheenhub_layout_test"
    );
    let db = sea_orm::Database::connect(url).await.unwrap();
    let row = db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            "SELECT current_database() AS name".to_owned(),
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.try_get::<String>("", "name").unwrap(),
        "cheenhub_layout_test"
    );
    db
}

#[tokio::test]
#[ignore = "Нужна изолированная cheenhub_layout_test с миграциями и CHEENHUB_LAYOUT_TEST_DATABASE_URL"]
async fn cleanup_removes_inactive_users_expired_receipts_and_preserves_live_receipts() {
    let db = database().await;
    let store = LayoutStore::postgres(db.clone()).await.unwrap();
    let admission = crate::features::server_layout::LayoutAdmission::default();
    let old_user = test_user(&db).await;
    let live_user = test_user(&db).await;
    let servers = [Uuid::new_v4(), Uuid::new_v4()];
    let mut ids = Vec::new();
    for user in [old_user, live_user] {
        let (snapshot, _, _) = store
            .process(user, &servers, None, &admission)
            .await
            .unwrap();
        let request = LayoutOperationRequest {
            operation_id: Uuid::new_v4(),
            expected_generation: snapshot.generation,
            expected_revision: snapshot.layout.revision,
            operation: LayoutOperation::MoveServer {
                server: ServerRef {
                    instance_id: snapshot.instance_id,
                    server_id: servers[0],
                },
                position: MovePosition::Last,
            },
        };
        let (_, status, _) = store
            .process(user, &servers, Some(&request), &admission)
            .await
            .unwrap();
        assert_eq!(status, Some(LayoutOperationStatus::Applied));
        ids.push(request.operation_id);
    }
    let now = Utc::now();
    let mut old = receipt::Entity::find_by_id((old_user, ids[0]))
        .one(&db)
        .await
        .unwrap()
        .unwrap()
        .into_active_model();
    old.applied_at = Set(now - RECEIPT_RETENTION - Duration::seconds(1));
    old.update(&db).await.unwrap();
    let mut live = receipt::Entity::find_by_id((live_user, ids[1]))
        .one(&db)
        .await
        .unwrap()
        .unwrap()
        .into_active_model();
    live.applied_at = Set(now - RECEIPT_RETENTION + Duration::seconds(1));
    live.update(&db).await.unwrap();
    let (before, _, _) = store
        .process(old_user, &servers, None, &admission)
        .await
        .unwrap();

    assert!(store.cleanup_expired_receipts(now).await.unwrap() >= 1);
    assert!(
        receipt::Entity::find_by_id((old_user, ids[0]))
            .one(&db)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        receipt::Entity::find_by_id((live_user, ids[1]))
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );
    let (after, _, _) = store
        .process(old_user, &servers, None, &admission)
        .await
        .unwrap();
    assert_eq!(before, after);
    assert_eq!(store.cleanup_expired_receipts(now).await.unwrap(), 0);
}
