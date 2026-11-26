//! Простое in-memory-хранилище подписок сервера.

use anyhow::anyhow;
use async_trait::async_trait;
use chrono::Utc;
use std::sync::Mutex;
use uuid::Uuid;

use super::{ServerSubscriptionStore, SubscriptionChange};
use crate::features::server_subscriptions::domain::{ServerSubscription, SubscriptionStatus};

/// In-memory-хранилище подписок сервера для локального запуска и тестов.
#[derive(Default)]
pub(crate) struct InMemoryServerSubscriptionStore {
    pub(super) state: Mutex<Vec<ServerSubscription>>,
}

#[async_trait]
impl ServerSubscriptionStore for InMemoryServerSubscriptionStore {
    async fn cleanup_deleted_server(&self, server_id: &Uuid) -> anyhow::Result<()> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;
        state.retain(|subscription| subscription.server_id != *server_id);
        Ok(())
    }

    async fn count_active_subscriptions(&self, server_id: &Uuid) -> anyhow::Result<u32> {
        let state = self.state.lock().map_err(|_| poisoned())?;
        Ok(count_active(&state, server_id))
    }

    async fn active_server_ids(&self, user_id: &Uuid) -> anyhow::Result<Vec<Uuid>> {
        let state = self.state.lock().map_err(|_| poisoned())?;
        Ok(state
            .iter()
            .filter(|subscription| {
                subscription.user_id == *user_id
                    && subscription.status == SubscriptionStatus::Active
            })
            .map(|subscription| subscription.server_id)
            .collect())
    }

    async fn create_active(
        &self,
        server_id: Uuid,
        user_id: Uuid,
        amount_cents: i64,
        currency: String,
    ) -> anyhow::Result<SubscriptionChange> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;

        if state.iter().any(|subscription| {
            subscription.server_id == server_id
                && subscription.user_id == user_id
                && subscription.status == SubscriptionStatus::Active
        }) {
            return Err(super::ActiveSubscriptionExists.into());
        }

        let subscription = ServerSubscription {
            id: Uuid::new_v4(),
            server_id,
            user_id,
            amount_cents,
            currency,
            status: SubscriptionStatus::Active,
            started_at: Utc::now(),
            canceled_at: None,
        };

        state.push(subscription.clone());
        Ok(SubscriptionChange {
            subscription,
            active_count: count_active(&state, &server_id),
        })
    }

    async fn cancel_active(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
    ) -> anyhow::Result<Option<SubscriptionChange>> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;

        let position = state.iter().position(|subscription| {
            subscription.server_id == *server_id
                && subscription.user_id == *user_id
                && subscription.status == SubscriptionStatus::Active
        });

        let Some(position) = position else {
            return Ok(None);
        };

        let mut canceled = state[position].clone();
        canceled.status = SubscriptionStatus::Canceled;
        canceled.canceled_at = Some(Utc::now());
        state[position] = canceled.clone();

        Ok(Some(SubscriptionChange {
            subscription: canceled,
            active_count: count_active(&state, server_id),
        }))
    }
}

fn count_active(state: &[ServerSubscription], server_id: &Uuid) -> u32 {
    state
        .iter()
        .filter(|subscription| {
            subscription.server_id == *server_id
                && subscription.status == SubscriptionStatus::Active
        })
        .count() as u32
}

fn poisoned() -> anyhow::Error {
    anyhow!("in-memory server subscription store lock poisoned")
}

#[cfg(test)]
mod tests;
