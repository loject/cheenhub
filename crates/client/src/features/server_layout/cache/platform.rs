//! Выбор механизма сериализации изменений локального кеша.

#[cfg(target_family = "wasm")]
#[path = "web.rs"]
mod implementation;
#[cfg(not(target_family = "wasm"))]
#[path = "native.rs"]
mod implementation;

/// Читает атомарные записи кеша без блокировки записи и вне UI-потока на native.
pub(super) async fn read<T: Send + 'static>(
    operation: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    implementation::read(operation).await
}

/// Выполняет операцию хранилища под эксклюзивной блокировкой вне UI-потока на native.
/// Отмена ожидания отменяет ещё не начатую операцию; начатая транзакция завершается атомарно.
pub(super) async fn with_lock<T: Send + 'static>(
    key: &str,
    operation: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    implementation::with_lock(key, operation).await
}
