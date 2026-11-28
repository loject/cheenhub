//! Очередь изменений качества одного сервера внутри процесса.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use tokio::sync::{Mutex, OwnedMutexGuard, OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

const MAX_PUBLICATIONS_PER_SERVER: usize = 32;
const MAX_PUBLICATIONS_TOTAL: usize = 256;
const MAX_PUBLICATIONS_PER_USER: usize = 8;
const MAX_SYSTEM_PUBLICATIONS: usize = 16;

/// Зарезервированное место для одной незавершённой публикации качества.
///
/// Освобождается при отказе от операции или после завершения публикации.
pub(crate) struct QualityPublicationSlot {
    server_id: Uuid,
    _global: OwnedSemaphorePermit,
    _server: Option<OwnedSemaphorePermit>,
    _user: Option<OwnedSemaphorePermit>,
}

/// Сериализует запись качества и отдельно упорядочивает сетевые публикации.
pub(crate) struct ServerQualityChanges {
    locks: Mutex<HashMap<Uuid, Weak<Mutex<()>>>>,
    publications: std::sync::Mutex<HashMap<Uuid, oneshot::Receiver<()>>>,
    revision: AtomicU64,
    global_slots: Arc<Semaphore>,
    server_slots: std::sync::Mutex<HashMap<Uuid, Weak<Semaphore>>>,
    user_slots: std::sync::Mutex<HashMap<Uuid, Weak<Semaphore>>>,
    system_slots: Arc<Semaphore>,
}

impl Default for ServerQualityChanges {
    fn default() -> Self {
        Self {
            locks: Default::default(),
            publications: Default::default(),
            revision: Default::default(),
            global_slots: Arc::new(Semaphore::new(MAX_PUBLICATIONS_TOTAL)),
            server_slots: Default::default(),
            user_slots: Default::default(),
            system_slots: Arc::new(Semaphore::new(MAX_SYSTEM_PUBLICATIONS)),
        }
    }
}

impl ServerQualityChanges {
    /// Резервирует место авторизованного пользователя с общим лимитом на аккаунт.
    ///
    /// # Errors
    /// Возвращает ошибку, если исчерпан лимит пользователя, сервера или процесса.
    pub(crate) fn try_reserve_user(
        &self,
        server_id: Uuid,
        user_id: Uuid,
    ) -> anyhow::Result<QualityPublicationSlot> {
        let semaphore = {
            let mut slots = self.user_slots.lock().expect("quality user slots");
            slots.retain(|_, slot| slot.strong_count() > 0);
            slots
                .get(&user_id)
                .and_then(Weak::upgrade)
                .unwrap_or_else(|| {
                    let slot = Arc::new(Semaphore::new(MAX_PUBLICATIONS_PER_USER));
                    slots.insert(user_id, Arc::downgrade(&slot));
                    slot
                })
        };
        let user = semaphore.try_acquire_owned().map_err(|_| {
            tracing::debug!(%server_id, %user_id, "user quality publication capacity exhausted");
            anyhow::anyhow!("user quality publication capacity exhausted")
        })?;
        let mut slot = self.try_reserve(server_id)?;
        slot._user = Some(user);
        Ok(slot)
    }

    /// Резервирует независимое место для фоновой очистки аккаунтов.
    ///
    /// # Errors
    /// Возвращает ошибку при заполнении отдельного системного резерва.
    pub(crate) fn try_reserve_system(
        &self,
        server_id: Uuid,
    ) -> anyhow::Result<QualityPublicationSlot> {
        let global = self.system_slots.clone().try_acquire_owned().map_err(|_| {
            tracing::warn!(%server_id, "system quality publication capacity exhausted");
            anyhow::anyhow!("system quality publication capacity exhausted")
        })?;
        Ok(QualityPublicationSlot {
            server_id,
            _global: global,
            _server: None,
            _user: None,
        })
    }

    /// Резервирует место до мутации и создания фоновой задачи, не ожидая освобождения очереди.
    ///
    /// # Errors
    /// Возвращает ошибку при достижении предела сервера или всего процесса.
    pub(crate) fn try_reserve(&self, server_id: Uuid) -> anyhow::Result<QualityPublicationSlot> {
        let global = self.global_slots.clone().try_acquire_owned().map_err(|_| {
            tracing::warn!(%server_id, "global quality publication capacity exhausted");
            anyhow::anyhow!("global quality publication capacity exhausted")
        })?;
        let semaphore = {
            let mut slots = self.server_slots.lock().expect("quality publication slots");
            slots.retain(|_, slot| slot.strong_count() > 0);
            slots
                .get(&server_id)
                .and_then(Weak::upgrade)
                .unwrap_or_else(|| {
                    let slot = Arc::new(Semaphore::new(MAX_PUBLICATIONS_PER_SERVER));
                    slots.insert(server_id, Arc::downgrade(&slot));
                    slot
                })
        };
        let server = semaphore.try_acquire_owned().map_err(|_| {
            tracing::warn!(%server_id, "server quality publication capacity exhausted");
            anyhow::anyhow!("server quality publication capacity exhausted")
        })?;
        Ok(QualityPublicationSlot {
            server_id,
            _global: global,
            _server: Some(server),
            _user: None,
        })
    }

    /// Возвращает текущую монотонную ревизию качества в пределах процесса.
    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    /// Выделяет новую ревизию под блокировкой изменения качества сервера.
    pub(crate) fn next_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Ставит публикацию в FIFO под блокировкой записи, не ожидая сетевого I/O.
    ///
    /// Вызывающий освобождает блокировку качества до ожидания JoinHandle.
    /// Отмена ожидающего запроса не отменяет уже поставленную публикацию.
    pub(crate) fn enqueue<T: Send + 'static>(
        &self,
        slot: QualityPublicationSlot,
        publication: impl Future<Output = T> + Send + 'static,
    ) -> JoinHandle<T> {
        let server_id = slot.server_id;
        let (done, next) = oneshot::channel();
        let previous = {
            let mut pending = self.publications.lock().expect("quality publication queue");
            pending.retain(|_, tail| {
                matches!(tail.try_recv(), Err(oneshot::error::TryRecvError::Empty))
            });
            pending.insert(server_id, next)
        };
        tracing::debug!(%server_id, "queued server quality publication");
        tokio::spawn(async move {
            let _slot = slot;
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            let result = publication.await;
            let _ = done.send(());
            result
        })
    }

    /// Сериализует изменения качества, удаление доступа и регистрацию голосового присутствия.
    ///
    /// Вызывающий код освобождает блокировку до сетевых публикаций.
    pub(crate) async fn lock(&self, server_id: Uuid) -> OwnedMutexGuard<()> {
        let server_lock = {
            let mut locks = self.locks.lock().await;
            locks.retain(|_, lock| lock.strong_count() > 0);
            locks
                .get(&server_id)
                .and_then(Weak::upgrade)
                .unwrap_or_else(|| {
                    let lock = Arc::new(Mutex::new(()));
                    locks.insert(server_id, Arc::downgrade(&lock));
                    lock
                })
        };
        server_lock.lock_owned().await
    }
}

#[cfg(test)]
mod tests;
