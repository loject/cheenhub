//! Регрессии атомарного исключения и повторного вступления.

use super::super::{AcceptInviteOutcome, PostgresServerStore, ServerStore};
use crate::features::auth::{
    domain::RegistrationLegalAcceptance,
    infrastructure::{AuthStore, PostgresAuthStore},
};
use chrono::{Duration, Utc};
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
async fn excluded_member_cannot_consume_invite_until_expiry() {
    let db = database().await;
    let owner = test_user(&db).await;
    let member = test_user(&db).await;
    let store = PostgresServerStore::new(db);
    let server = store
        .insert_server(&owner, "Exclusion test".into())
        .await
        .unwrap();
    store
        .insert_server_member(&server.id, &member)
        .await
        .unwrap();
    let invite = store
        .insert_server_invite(&server.id, &owner, Some(1), None)
        .await
        .unwrap();
    let now = chrono::DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).unwrap();
    let until = now + Duration::minutes(10);

    assert!(
        store
            .exclude_server_member(&server.id, &member, &owner, until)
            .await
            .unwrap()
    );
    assert_eq!(
        store
            .accept_server_invite(&invite.id, &member, now)
            .await
            .unwrap(),
        AcceptInviteOutcome::Excluded(until)
    );
    assert!(
        store
            .find_active_server_member(&server.id, &member)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(store.count_server_invite_uses(&invite.id).await.unwrap(), 0);

    assert_eq!(
        store
            .accept_server_invite(&invite.id, &member, until)
            .await
            .unwrap(),
        AcceptInviteOutcome::Accepted
    );
    assert!(
        store
            .find_active_server_member(&server.id, &member)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(store.count_server_invite_uses(&invite.id).await.unwrap(), 1);
    store.delete_owned_server(&server.id, &owner).await.unwrap();
}

#[tokio::test]
#[ignore = "Нужна изолированная cheenhub_layout_test с миграциями и CHEENHUB_LAYOUT_TEST_DATABASE_URL"]
async fn concurrent_acceptance_and_exclusion_leave_no_active_membership() {
    let db = database().await;
    let owner = test_user(&db).await;
    let member = test_user(&db).await;
    let store = PostgresServerStore::new(db);
    for _ in 0..12 {
        let server = store
            .insert_server(&owner, "Exclusion race test".into())
            .await
            .unwrap();
        store
            .insert_server_member(&server.id, &member)
            .await
            .unwrap();
        let invite = store
            .insert_server_invite(&server.id, &owner, None, None)
            .await
            .unwrap();
        let now = chrono::DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).unwrap();
        let until = now + Duration::minutes(10);

        let (accepted, excluded) =
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                tokio::join!(
                    store.accept_server_invite(&invite.id, &member, now),
                    store.exclude_server_member(&server.id, &member, &owner, until)
                )
            })
            .await
            .expect("операции не должны взаимно блокироваться");

        assert!(excluded.unwrap());
        let accepted = accepted.unwrap();
        assert!(
            accepted == AcceptInviteOutcome::AlreadyMember
                || accepted == AcceptInviteOutcome::Excluded(until)
        );
        assert!(
            store
                .find_active_server_member(&server.id, &member)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(store.count_server_invite_uses(&invite.id).await.unwrap(), 0);
        store.delete_owned_server(&server.id, &owner).await.unwrap();
    }
}
