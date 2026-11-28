//! Подтверждённое и оптимистичное состояние персональной конфигурации.

use super::{api, cache, realtime};
use crate::features::{
    app::current_user::CurrentUserContext, server_registry::ServerRegistry, toast::ToastHandle,
};
use cheenhub_contracts::server_layout::{
    LayoutOperation, LayoutOperationRequest, LayoutOperationStatus, LayoutSnapshot,
};
use dioxus::prelude::*;
use uuid::Uuid;

const MAX_CONFLICT_RETRIES: usize = 2;
const INITIAL_LOAD_RETRY_MS: u32 = 1_000;
const MAX_LOAD_RETRY_MS: u32 = 15_000;

fn next_load_retry_delay(delay: u32) -> u32 {
    delay.saturating_mul(2).min(MAX_LOAD_RETRY_MS)
}

#[derive(Clone, Copy)]
pub(super) struct LayoutState {
    user_id: Uuid,
    cache_observation: Signal<cache::LayoutObservation>,
    pub(super) confirmed: Signal<Option<LayoutSnapshot>>,
    /// Момент получения изменённого подтверждённого снимка в текущей сессии.
    pub(super) confirmed_changed_at: Signal<Option<web_time::Instant>>,
    pub(super) optimistic: Signal<Option<LayoutSnapshot>>,
    pub(super) error: Signal<Option<String>>,
    pub(super) loading: Signal<bool>,
    pub(super) ready: Signal<bool>,
    pub(super) synced: Signal<bool>,
    pub(super) pending: Signal<bool>,
    pub(super) subscription_error: Signal<Option<String>>,
    buffered_event: Signal<Option<LayoutSnapshot>>,
    reload: Signal<u64>,
    connection_epoch: Signal<u64>,
    toast: ToastHandle,
}

pub(super) fn use_layout(on_refresh_catalog: EventHandler<()>) -> LayoutState {
    let user = use_context::<CurrentUserContext>().require_user();
    let user_id = Uuid::parse_str(&user.id).expect("authenticated user UUID");
    let registry = use_context::<ServerRegistry>();
    let membership = use_memo(move || {
        registry
            .list()
            .into_iter()
            .map(|server| server.id)
            .collect::<Vec<_>>()
    });
    let mut state = LayoutState {
        user_id,
        cache_observation: use_signal(cache::LayoutObservation::default),
        confirmed: use_signal(|| None),
        confirmed_changed_at: use_signal(|| None),
        optimistic: use_signal(|| None),
        error: use_signal(|| None),
        loading: use_signal(|| false),
        ready: use_signal(|| false),
        synced: use_signal(|| false),
        pending: use_signal(|| false),
        subscription_error: use_signal(|| None),
        buffered_event: use_signal(|| None),
        reload: use_signal(|| 0),
        connection_epoch: use_signal(|| 0),
        toast: use_context::<ToastHandle>(),
    };
    realtime::use_subscription(state, on_refresh_catalog);
    use_resource(move || {
        let _ = membership();
        let reload = (state.reload)();
        let ready = (state.ready)();
        state.loading.set(true);
        state.synced.set(false);
        state.buffered_event.set(None);
        let epoch = (state.connection_epoch)();
        async move {
            debug!(
                ready,
                epoch, "loading server layout independently of realtime subscription"
            );
            let mut delay = INITIAL_LOAD_RETRY_MS;
            loop {
                if !state.is_current(epoch, reload) {
                    return;
                }
                state.loading.set(true);
                let cached = cache::read_layout(state.user_id).await;
                if !state.is_current(epoch, reload) || *state.ready.peek() != ready {
                    return;
                }
                let observation = match cached {
                    Some((observation, snapshot)) => {
                        if state.confirmed.peek().is_none() {
                            state.cache_observation.set(observation);
                            if let Some(snapshot) = snapshot {
                                debug!(
                                    revision = snapshot.layout.revision,
                                    "loaded cached server layout asynchronously"
                                );
                                state.confirmed.set(Some(snapshot));
                            }
                        }
                        observation
                    }
                    None => *state.cache_observation.peek(),
                };
                let result = api::load(state.user_id).await;
                if !state.is_current(epoch, reload) {
                    return;
                }
                match result {
                    Ok(snapshot) => {
                        let buffered = state.buffered_event.peek().clone();
                        if buffered
                            .as_ref()
                            .is_some_and(|event| !same_generation(event, &snapshot))
                        {
                            state.buffered_event.set(None);
                            debug!(
                                "server layout generation changed during load; verifying with another GET"
                            );
                            continue;
                        }
                        let accepted = state
                            .replace_confirmed(merge_loaded(snapshot, buffered), Some(observation))
                            .await;
                        if !state.is_current(epoch, reload) || *state.ready.peek() != ready {
                            return;
                        }
                        if accepted {
                            state.error.set(None);
                            state.synced.set(ready);
                            state.loading.set(false);
                            return;
                        }
                        // Следующий GET должен наблюдать новую эпоху и не использовать старый буфер.
                        state.buffered_event.set(None);
                        debug!(
                            epoch,
                            delay_ms = delay,
                            "retrying server layout load after cache conflict"
                        );
                    }
                    Err(error) => {
                        warn!(%error, delay_ms = delay, "failed to load server layout; retrying");
                        state.error.set(Some(error));
                        state.loading.set(false);
                    }
                }
                crate::features::runtime::sleep_ms(delay).await;
                delay = next_load_retry_delay(delay);
            }
        }
    });
    state
}

impl LayoutState {
    /// Инвалидирует текущую синхронизацию, не удаляя подтверждённый локальный снимок.
    pub(super) fn disconnected(mut self) {
        self.ready.set(false);
        self.synced.set(false);
        self.buffered_event.set(None);
        self.loading.set(false);
        self.optimistic.set(None);
        self.connection_epoch
            .with_mut(|value| *value = value.wrapping_add(1));
        debug!("server layout synchronization invalidated");
    }

    /// Буферизует события до получения авторитетной REST-ревизии.
    pub(super) async fn accept_event(mut self, snapshot: LayoutSnapshot) {
        if !*self.synced.peek() {
            let newer = self
                .buffered_event
                .peek()
                .as_ref()
                .is_none_or(|current| is_newer(current, &snapshot));
            if newer {
                self.buffered_event.set(Some(snapshot));
            }
            return;
        }
        if self
            .confirmed
            .peek()
            .as_ref()
            .is_some_and(|current| !same_generation(current, &snapshot))
        {
            self.synced.set(false);
            self.optimistic.set(None);
            self.retry();
            return;
        }
        self.accept(snapshot).await;
    }

    fn is_current(self, epoch: u64, reload: u64) -> bool {
        *self.connection_epoch.peek() == epoch && *self.reload.peek() == reload
    }

    async fn accept(mut self, snapshot: LayoutSnapshot) {
        let epoch = *self.connection_epoch.peek();
        let reload = *self.reload.peek();
        let newer = self
            .confirmed
            .peek()
            .as_ref()
            .is_none_or(|current| is_newer(current, &snapshot));
        let needs_reload = if newer {
            !self.replace_confirmed(snapshot, None).await
        } else {
            // После отката новая ревизия может быть меньше локальной подтверждённой.
            cache::read_layout(self.user_id)
                .await
                .is_some_and(|(observation, _)| {
                    !observation.same_epoch(*self.cache_observation.peek())
                })
        };
        if needs_reload && self.is_current(epoch, reload) && *self.synced.peek() {
            debug!(user_id = %self.user_id, "server layout cache epoch changed; requesting authoritative reload");
            self.synced.set(false);
            self.optimistic.set(None);
            self.retry();
        }
    }

    async fn replace_confirmed(
        mut self,
        snapshot: LayoutSnapshot,
        authoritative: Option<cache::LayoutObservation>,
    ) -> bool {
        let epoch = *self.connection_epoch.peek();
        let reload = *self.reload.peek();
        let observed = authoritative.unwrap_or_else(|| *self.cache_observation.peek());
        let result = cache::save(self.user_id, &snapshot, observed, authoritative.is_some()).await;
        if !self.is_current(epoch, reload) {
            debug!(
                epoch,
                reload, "discarded server layout snapshot after cache lock wait"
            );
            return false;
        }
        if authoritative.is_some() {
            if self
                .buffered_event
                .peek()
                .as_ref()
                .is_some_and(|event| is_newer(&snapshot, event))
            {
                debug!("new server layout event received during cache lock wait; reloading");
                return false;
            }
        } else {
            if !*self.synced.peek() {
                return false;
            }
            if let Some(current) = self.confirmed.peek().as_ref() {
                if !same_generation(current, &snapshot) {
                    return false;
                }
                if current.layout.revision >= snapshot.layout.revision {
                    return true;
                }
            }
        }
        match result {
            Ok(saved) => self.cache_observation.set(saved),
            Err(reason) => {
                debug!(
                    ?reason,
                    "rejected confirmed server layout; requesting reload"
                );
                return false;
            }
        }
        let changed = self.confirmed.peek().as_ref() != Some(&snapshot);
        if changed {
            debug!(
                revision = snapshot.layout.revision,
                "accepted server layout snapshot"
            );
            self.confirmed_changed_at
                .set(Some(web_time::Instant::now()));
            self.confirmed.set(Some(snapshot));
            self.optimistic.set(None);
        }
        true
    }

    pub(super) fn retry(mut self) {
        self.synced.set(false);
        self.optimistic.set(None);
        self.reload.with_mut(|value| *value = value.wrapping_add(1));
    }

    pub(super) fn submit(mut self, operation: LayoutOperation) {
        if !*self.ready.peek()
            || !*self.synced.peek()
            || *self.pending.peek()
            || *self.loading.peek()
            || self.error.peek().is_some()
        {
            return;
        }
        self.pending.set(true);
        spawn(async move {
            let result = self.apply_with_retry(operation).await;
            self.optimistic.set(None);
            self.pending.set(false);
            if let Err(error) = result {
                warn!(%error, "server layout operation failed");
                self.toast.warning(error);
                self.retry();
            }
        });
    }

    async fn apply_with_retry(mut self, operation: LayoutOperation) -> Result<(), String> {
        let operation_id = Uuid::new_v4();
        let epoch = *self.connection_epoch.peek();
        let origin = self
            .confirmed
            .peek()
            .clone()
            .ok_or_else(|| "Порядок серверов ещё не загружен.".to_owned())?;
        for attempt in 0..=MAX_CONFLICT_RETRIES {
            if !*self.ready.peek() || !*self.synced.peek() || *self.connection_epoch.peek() != epoch
            {
                return Err("Соединение прервано. Проверь актуальный порядок серверов.".to_owned());
            }
            let mut next = self
                .confirmed
                .peek()
                .clone()
                .ok_or_else(|| "Порядок серверов ещё не загружен.".to_owned())?;
            if !same_generation(&origin, &next) {
                return Err("Порядок серверов изменился. Повтори действие.".to_owned());
            }
            let expected_revision = next.layout.revision;
            let expected_generation = next.generation;
            next.layout
                .apply(&operation)
                .map_err(|_| "Список серверов изменился. Действие больше недоступно.".to_owned())?;
            let request = LayoutOperationRequest {
                operation_id,
                expected_generation,
                expected_revision,
                operation: operation.clone(),
            };
            debug!(%operation_id, expected_revision, attempt, "saving server layout operation");
            self.optimistic.set(Some(next));
            let response = api::apply(self.user_id, &request).await?;
            let current_snapshot = self.confirmed.peek().clone();
            let can_accept_snapshot = *self.connection_epoch.peek() == epoch
                && *self.ready.peek()
                && *self.synced.peek()
                && current_snapshot.as_ref().is_some_and(|current| {
                    same_generation(current, &response.snapshot)
                        && expected_generation == response.snapshot.generation
                });
            match response_disposition(&response.status, can_accept_snapshot) {
                ResponseDisposition::UseSnapshot => {}
                ResponseDisposition::ConfirmedReload => {
                    debug!(%operation_id, "confirmed server layout operation during resynchronization");
                    // Новый GET начинается после подтверждённой записи, а не до неё.
                    self.retry();
                    return Ok(());
                }
                ResponseDisposition::UnconfirmedReload => {
                    return Err("Порядок серверов изменился. Обновляем конфигурацию.".to_owned());
                }
            }
            if response.status == LayoutOperationStatus::Conflict
                && response.snapshot.layout.revision < expected_revision
            {
                return Err("Порядок серверов изменился. Обновляем конфигурацию.".to_owned());
            }
            self.accept(response.snapshot).await;
            match response.status {
                LayoutOperationStatus::Applied | LayoutOperationStatus::AlreadyApplied => {
                    return Ok(());
                }
                LayoutOperationStatus::Conflict if attempt < MAX_CONFLICT_RETRIES => continue,
                LayoutOperationStatus::Conflict => {
                    return Err("Порядок серверов изменился. Повтори действие.".to_owned());
                }
                LayoutOperationStatus::Invalid => {
                    return Err("Это перемещение больше недоступно.".to_owned());
                }
            }
        }
        Err("Не удалось сохранить порядок серверов.".to_owned())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ResponseDisposition {
    UseSnapshot,
    ConfirmedReload,
    UnconfirmedReload,
}

fn response_disposition(
    status: &LayoutOperationStatus,
    can_accept_snapshot: bool,
) -> ResponseDisposition {
    if can_accept_snapshot {
        ResponseDisposition::UseSnapshot
    } else if matches!(
        status,
        LayoutOperationStatus::Applied | LayoutOperationStatus::AlreadyApplied
    ) {
        ResponseDisposition::ConfirmedReload
    } else {
        ResponseDisposition::UnconfirmedReload
    }
}

fn same_generation(current: &LayoutSnapshot, incoming: &LayoutSnapshot) -> bool {
    current.instance_id == incoming.instance_id && current.generation == incoming.generation
}

fn is_newer(current: &LayoutSnapshot, incoming: &LayoutSnapshot) -> bool {
    !same_generation(current, incoming) || current.layout.revision < incoming.layout.revision
}

fn merge_loaded(loaded: LayoutSnapshot, buffered: Option<LayoutSnapshot>) -> LayoutSnapshot {
    buffered
        .filter(|event| {
            same_generation(event, &loaded) && event.layout.revision > loaded.layout.revision
        })
        .unwrap_or(loaded)
}

#[cfg(test)]
mod tests;
