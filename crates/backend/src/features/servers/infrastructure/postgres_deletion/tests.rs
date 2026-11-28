//! Проверяет сериализацию вступления и удаления на реальной PostgreSQL.

use super::super::{AcceptInviteOutcome, PostgresServerStore, ServerStore};
use crate::features::auth::{
    domain::RegistrationLegalAcceptance,
    infrastructure::{AuthStore, PostgresAuthStore},
};
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection};
use std::time::Duration;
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
async fn concurrent_invite_acceptance_and_deletion_preserve_membership_notification() {
    let db = database().await;
    let store = PostgresServerStore::new(db);
    let owner = test_user(&database().await).await;
    let member = test_user(&database().await).await;
    for _ in 0..12 {
        let server = store
            .insert_server(&owner, "Layout race test".into())
            .await
            .unwrap();
        store
            .insert_server_member(&server.id, &owner)
            .await
            .unwrap();
        let invite = store
            .insert_server_invite(&server.id, &owner, None, None)
            .await
            .unwrap();
        let (accepted, deleted) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(
                store.accept_server_invite(&invite.id, &member, Utc::now()),
                store.delete_owned_server(&server.id, &owner)
            )
        })
        .await
        .expect("операции не должны взаимно блокироваться");
        let users = deleted.unwrap().expect("сервер должен удалиться");
        assert!(users.contains(&owner));
        match accepted.unwrap() {
            AcceptInviteOutcome::Accepted => assert!(users.contains(&member)),
            AcceptInviteOutcome::NotFound => assert!(!users.contains(&member)),
            _ => panic!("неожиданный результат принятия действительного приглашения"),
        }
        assert!(store.find_server(&server.id).await.unwrap().is_none());
        assert!(store.list_servers(&member).await.unwrap().is_empty());
    }
}
