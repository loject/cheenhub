//! Общая изолированная PostgreSQL-база для тестов подписок.

use cheenhub_migrations::{Migrator, MigratorTrait};
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DbBackend, DbConn, Statement};
use std::sync::OnceLock;
use tokio::sync::Mutex;

/// Возвращает общий мьютекс сериализации тестов, работающих с одной изолированной
/// тестовой базой.
///
/// Каждый тест пересоздаёт схему через `Migrator::fresh`, поэтому одновременный
/// запуск тестов в одном процессе мог бы очистить базу под другим тестом.
pub(in crate::features::server_subscriptions) fn db_test_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

pub(in crate::features::server_subscriptions) async fn dedicated_database(
    max_connections: u32,
) -> DbConn {
    let database_url = std::env::var("CHEENHUB_TEST_DATABASE_URL")
        .expect("нужна изолированная база и CHEENHUB_TEST_DATABASE_URL");
    let mut options = ConnectOptions::new(database_url);
    options
        .max_connections(max_connections)
        .acquire_timeout(std::time::Duration::from_secs(2));
    let db = Database::connect(options)
        .await
        .expect("подключение к тестовой PostgreSQL-базе");
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT current_database() AS name".to_owned(),
        ))
        .await
        .expect("проверка имени тестовой базы")
        .expect("PostgreSQL должен вернуть имя базы");
    let name: String = row.try_get("", "name").expect("имя базы должно читаться");
    assert_eq!(
        name, "cheenhub_subscriptions_test",
        "запрещено очищать базу с другим именем"
    );

    Migrator::fresh(&db)
        .await
        .expect("создание чистой схемы тестовой базы");
    db
}
