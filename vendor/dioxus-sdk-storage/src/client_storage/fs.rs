use crate::{StorageChannelPayload, StorageSubscription};
use dioxus::logger::tracing::trace;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{OnceLock, RwLock};
use tokio::sync::watch::{Receiver, channel};

use crate::{StorageBacking, StorageSubscriber, serde_to_string, try_serde_from_string};

#[doc(hidden)]
/// Sets the directory where the storage files are located.
pub fn set_directory(path: std::path::PathBuf) {
    LOCATION.set(path).unwrap();
}

#[doc(hidden)]
pub fn set_dir_name(name: &str) {
    set_directory(
        directories::BaseDirs::new()
            .unwrap()
            .data_local_dir()
            .join(name),
    )
}

/// The location where the storage files are located.
static LOCATION: OnceLock<std::path::PathBuf> = OnceLock::new();

/// Set a value in the configured storage location using the key as the file name.
fn set<T: Serialize>(key: String, value: &T) {
    write_value(key, value).unwrap();
}

fn write_value<T: Serialize>(key: String, value: &T) -> std::io::Result<()> {
    let as_str = serde_to_string(value);
    let path = LOCATION.get().ok_or_else(|| std::io::Error::other("storage directory is not configured"))?;
    std::fs::create_dir_all(path)?;
    let file_path = path.join(key);
    let mut file = std::fs::File::create(file_path)?;
    file.write_all(as_str.as_bytes())
}

/// Get a value from the configured storage location using the key as the file name.
fn get<T: DeserializeOwned>(key: &str) -> Option<T> {
    let path = LOCATION.get()?.join(key);
    let s = std::fs::read_to_string(path).ok()?;
    try_serde_from_string(&s)
}

#[derive(Clone)]
pub struct LocalStorage;

impl LocalStorage {
    /// Выполняет операцию под межпроцессной блокировкой без ожидания занятого ключа.
    /// Возвращает None, если другая транзакция удерживает блокировку.
    ///
    /// # Errors
    /// Каталог не настроен или файловая система отказала в блокировке.
    pub fn try_with_lock<T>(key: &str, operation: impl FnOnce() -> T) -> Result<Option<T>, String> {
        let directory = LOCATION.get().ok_or_else(|| "storage directory is not configured".to_owned())?;
        std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(directory.join(key)).map_err(|error| error.to_string())?;
        match file.try_lock() {
            Ok(()) => {},
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        }
        let result = operation();
        drop(file);
        Ok(Some(result))
    }

    /// Записывает независимую запись без паники при ошибке файловой системы.
    /// Не уведомляет подписчиков; предназначено для необязательного кеша.
    ///
    /// # Errors
    /// Каталог не настроен или запись файла не удалась.
    pub fn try_set<T: Serialize>(key: String, value: &T) -> Result<(), String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let result = (|| -> std::io::Result<()> {
            let directory = LOCATION.get().ok_or_else(|| std::io::Error::other("storage directory is not configured"))?;
            std::fs::create_dir_all(directory)?;
            let target = directory.join(key);
            let temporary = loop {
                let path = directory.join(format!(".cache-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
                match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                    Ok(file) => break (path, file),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error),
                }
            };
            let (path, mut file) = temporary;
            let result = file.write_all(serde_to_string(value).as_bytes());
            drop(file);
            let result = result.and_then(|()| std::fs::rename(&path, target));
            if result.is_err() { let _ = std::fs::remove_file(path); }
            result
        })();
        result.map_err(|error| error.to_string())
    }
}

impl StorageBacking for LocalStorage {
    type Key = String;

    fn set<T: Serialize + Send + Sync + Clone + 'static>(key: String, value: &T) {
        let key_clone = key.clone();
        let value_clone = (*value).clone();
        set(key, value);

        // If the subscriptions map is not initialized, we don't need to notify any subscribers.
        if let Some(subscriptions) = SUBSCRIPTIONS.get() {
            let read_binding = subscriptions.read().unwrap();
            if let Some(subscription) = read_binding.get(&key_clone) {
                subscription
                    .tx
                    .send(StorageChannelPayload::new(value_clone))
                    .unwrap();
            }
        }
    }

    fn get<T: DeserializeOwned>(key: &String) -> Option<T> {
        get(key)
    }
}

// Note that this module contains an optimization that differs from the web version. Dioxus Desktop runs all windows in
// the same thread, meaning that we can just directly notify the subscribers via the same channels, rather than using the
// storage event listener.
impl StorageSubscriber<LocalStorage> for LocalStorage {
    fn subscribe<T: DeserializeOwned + Send + Sync + Clone + 'static>(
        key: &<LocalStorage as StorageBacking>::Key,
    ) -> Receiver<StorageChannelPayload> {
        // Initialize the subscriptions map if it hasn't been initialized yet.
        let subscriptions = SUBSCRIPTIONS.get_or_init(|| RwLock::new(HashMap::new()));

        // Check if the subscription already exists. If it does, return the existing subscription's channel.
        // If it doesn't, create a new subscription and return its channel.
        let read_binding = subscriptions.read().unwrap();
        match read_binding.get(key) {
            Some(subscription) => subscription.tx.subscribe(),
            None => {
                drop(read_binding);
                let (tx, rx) = channel::<StorageChannelPayload>(StorageChannelPayload::default());
                let subscription = StorageSubscription::new::<LocalStorage, T>(tx, key.clone());

                subscriptions
                    .write()
                    .unwrap()
                    .insert(key.clone(), subscription);
                rx
            }
        }
    }

    fn unsubscribe(key: &<LocalStorage as StorageBacking>::Key) {
        trace!("Unsubscribing from \"{}\"", key);

        // Fail silently if unsubscribe is called but the subscriptions map isn't initialized yet.
        if let Some(subscriptions) = SUBSCRIPTIONS.get() {
            let read_binding = subscriptions.read().unwrap();

            // If the subscription exists, remove it from the subscriptions map.
            if read_binding.contains_key(key) {
                trace!("Found entry for \"{}\"", key);
                drop(read_binding);
                subscriptions.write().unwrap().remove(key);
            }
        }
    }
}

/// A map of all the channels that are currently subscribed to and the getters for the corresponding storage entry.
/// This gets initialized lazily.
static SUBSCRIPTIONS: OnceLock<RwLock<HashMap<String, StorageSubscription>>> = OnceLock::new();
