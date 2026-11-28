//! Межпроцессная сериализация изменений нативного кеша.

const RETRY_DELAYS_MS: [u32; 5] = [20, 40, 80, 160, 320];

/// Читает атомарно опубликованные записи на рабочем потоке.
pub(super) async fn read<T: Send + 'static>(
    operation: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (sender, receiver) = futures_channel::oneshot::channel();
    std::thread::Builder::new()
        .name("server-layout-cache-read".to_owned())
        .spawn(move || {
            if !sender.is_canceled() {
                let _ = sender.send(operation());
            }
        })
        .map_err(|error| error.to_string())?;
    receiver.await.map_err(|error| error.to_string())
}

/// Выполняет транзакцию на рабочем потоке, не блокируя UI файловым вводом-выводом.
pub(super) async fn with_lock<T: Send + 'static>(
    key: &str,
    operation: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let key = key.to_owned();
    let (sender, receiver) = futures_channel::oneshot::channel();
    std::thread::Builder::new()
        .name("server-layout-cache".to_owned())
        .spawn(move || {
            let mut operation = Some(operation);
            let result = (|| {
                for delay in RETRY_DELAYS_MS
                    .into_iter()
                    .map(Some)
                    .chain(std::iter::once(None))
                {
                    if sender.is_canceled() {
                        return Err("Native cache transaction canceled".to_owned());
                    }
                    if let Some(result) =
                        dioxus_sdk_storage::LocalStorage::try_with_lock(&key, || {
                            if sender.is_canceled() {
                                return Err("Native cache transaction canceled".to_owned());
                            }
                            Ok(operation.take().expect("cache transaction runs once")())
                        })?
                    {
                        return result;
                    }
                    if let Some(delay) = delay {
                        std::thread::sleep(std::time::Duration::from_millis(u64::from(delay)));
                    }
                }
                dioxus::prelude::debug!("native server layout cache lock remained busy");
                Err("Native cache lock remained busy".to_owned())
            })();
            let _ = sender.send(result);
        })
        .map_err(|error| error.to_string())?;
    receiver.await.map_err(|error| error.to_string())?
}
