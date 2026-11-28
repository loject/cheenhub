//! Ограничение незавершённых операций раскладки и изменений членства.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

const MAX_TOTAL: usize = 256;
const MAX_PER_USER: usize = 8;
pub(super) const BULK_CONCURRENCY: usize = 8;
const MAX_BULK_JOBS: usize = 16;
const DELIVERY_BURST: u32 = 40;
const DELIVERY_INTERVAL: Duration = Duration::from_millis(250);
const MUTATION_BURST: u32 = 10;
const MUTATION_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Default)]
struct MutationBudget {
    users: HashMap<Uuid, Instant>,
}

impl MutationBudget {
    fn try_take(&mut self, user_id: Uuid, now: Instant) -> bool {
        self.try_take_with_limits(user_id, now, MUTATION_INTERVAL, MUTATION_BURST)
    }

    fn try_take_with_limits(
        &mut self,
        user_id: Uuid,
        now: Instant,
        interval: Duration,
        burst: u32,
    ) -> bool {
        // Время виртуального исчерпания бюджета позволяет удалять полностью восстановленные записи.
        self.users.retain(|_, until| *until > now);
        let until = self.users.entry(user_id).or_insert(now);
        let next = *until + interval;
        if next.duration_since(now) > interval * burst {
            return false;
        }
        *until = next;
        true
    }
}

/// Исчерпан бюджет новых операций или их доставки.
#[derive(Debug)]
pub(super) struct MutationRateExceeded;

impl std::fmt::Display for MutationRateExceeded {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("server layout rate exceeded")
    }
}

impl std::error::Error for MutationRateExceeded {}

/// Резервация ресурсов до завершения записи и согласования членства.
pub(crate) struct LayoutAdmissionPermit {
    _global: OwnedSemaphorePermit,
    _user: OwnedSemaphorePermit,
}

/// Общий предел незавершённых действий раскладки и членства в процессе.
pub(crate) struct LayoutAdmission {
    global: Arc<Semaphore>,
    users: Mutex<HashMap<Uuid, Weak<Semaphore>>>,
    bulk: Semaphore,
    bulk_jobs: Arc<Semaphore>,
    mutations: Mutex<MutationBudget>,
    deliveries: Mutex<MutationBudget>,
}

impl Default for LayoutAdmission {
    fn default() -> Self {
        Self {
            global: Arc::new(Semaphore::new(MAX_TOTAL)),
            users: Mutex::new(HashMap::new()),
            bulk: Semaphore::new(BULK_CONCURRENCY),
            bulk_jobs: Arc::new(Semaphore::new(MAX_BULK_JOBS)),
            mutations: Mutex::new(MutationBudget::default()),
            deliveries: Mutex::new(MutationBudget::default()),
        }
    }
}

impl LayoutAdmission {
    /// Ограничивает частоту запросов изменения раскладки отдельно от чтения и членства.
    /// Бюджет общий для всех сессий пользователя в текущем процессе.
    pub(super) fn try_mutation(&self, user_id: Uuid) -> anyhow::Result<()> {
        let mut budget = self
            .mutations
            .lock()
            .map_err(|_| anyhow::anyhow!("server layout mutation budget lock poisoned"))?;
        if !budget.try_take(user_id, Instant::now()) {
            tracing::debug!(%user_id, "server layout mutation rate exceeded");
            return Err(MutationRateExceeded.into());
        }
        Ok(())
    }

    /// Ограничивает все доставки, включая повторы подтверждённых действий.
    pub(super) fn try_delivery(&self, user_id: Uuid) -> anyhow::Result<()> {
        let mut budget = self
            .deliveries
            .lock()
            .map_err(|_| anyhow::anyhow!("server layout delivery budget lock poisoned"))?;
        if !budget.try_take_with_limits(user_id, Instant::now(), DELIVERY_INTERVAL, DELIVERY_BURST)
        {
            tracing::debug!(%user_id, "server layout delivery rate exceeded");
            return Err(MutationRateExceeded.into());
        }
        Ok(())
    }

    /// Резервирует отдельное место для массового согласования до удаления сервера.
    ///
    /// # Errors
    /// Исчерпан лимит незавершённых массовых задач.
    pub(crate) fn try_reserve_bulk(&self) -> anyhow::Result<OwnedSemaphorePermit> {
        self.bulk_jobs.clone().try_acquire_owned().map_err(|_| {
            tracing::warn!("server layout bulk job capacity exhausted");
            anyhow::anyhow!("server layout bulk job capacity exhausted")
        })
    }

    /// Ограничивает совокупный параллелизм согласований после удаления серверов.
    pub(super) async fn bulk_slot(&self) -> tokio::sync::SemaphorePermit<'_> {
        self.bulk
            .acquire()
            .await
            .expect("bulk semaphore is never closed")
    }

    /// Резервирует ресурсы авторизованного пользователя без ожидания очереди.
    ///
    /// # Errors
    /// Исчерпан лимит пользователя или процесса.
    pub(crate) fn try_reserve(&self, user_id: Uuid) -> anyhow::Result<LayoutAdmissionPermit> {
        let global = self.global.clone().try_acquire_owned().map_err(|_| {
            tracing::warn!(%user_id, "server layout global operation capacity exhausted");
            anyhow::anyhow!("server layout operation capacity exhausted")
        })?;
        let semaphore = {
            let mut users = self
                .users
                .lock()
                .map_err(|_| anyhow::anyhow!("server layout admission lock poisoned"))?;
            users.retain(|_, slot| slot.strong_count() > 0);
            users
                .get(&user_id)
                .and_then(Weak::upgrade)
                .unwrap_or_else(|| {
                    let slot = Arc::new(Semaphore::new(MAX_PER_USER));
                    users.insert(user_id, Arc::downgrade(&slot));
                    slot
                })
        };
        let user = semaphore.try_acquire_owned().map_err(|_| {
            tracing::debug!(%user_id, "server layout user operation capacity exhausted");
            anyhow::anyhow!("server layout user operation capacity exhausted")
        })?;
        Ok(LayoutAdmissionPermit {
            _global: global,
            _user: user,
        })
    }
}

#[cfg(test)]
mod tests;
