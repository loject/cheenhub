//! Проверки порядка публикации при конкурирующих изменениях качества.

use std::time::Duration;

use cheenhub_contracts::rest::ServerVoiceSettings;
use tokio::sync::{Notify, mpsc};

use super::*;
use crate::features::server_subscriptions::infrastructure::{
    ServerSubscriptionStore, SubscriptionChange,
};
use crate::features::servers::application::update_voice_settings;

#[derive(Default)]
struct SubscriptionStoreProbe {
    inner: InMemoryServerSubscriptionStore,
    created: Notify,
    resume: Notify,
    fail_count_after_creation: bool,
}

#[async_trait::async_trait]
impl ServerSubscriptionStore for SubscriptionStoreProbe {
    async fn cleanup_deleted_server(&self, server_id: &Uuid) -> anyhow::Result<()> {
        self.inner.cleanup_deleted_server(server_id).await
    }

    async fn count_active_subscriptions(&self, server_id: &Uuid) -> anyhow::Result<u32> {
        let count = self.inner.count_active_subscriptions(server_id).await?;
        anyhow::ensure!(
            count == 0 || !self.fail_count_after_creation,
            "tier reads are unavailable after creation"
        );
        Ok(count)
    }

    async fn active_server_ids(&self, user_id: &Uuid) -> anyhow::Result<Vec<Uuid>> {
        self.inner.active_server_ids(user_id).await
    }

    async fn create_active(
        &self,
        server_id: Uuid,
        user_id: Uuid,
        amount_cents: i64,
        currency: String,
    ) -> anyhow::Result<SubscriptionChange> {
        let change = self
            .inner
            .create_active(server_id, user_id, amount_cents, currency)
            .await?;
        self.created.notify_one();
        self.resume.notified().await;
        Ok(change)
    }

    async fn cancel_active(
        &self,
        server_id: &Uuid,
        user_id: &Uuid,
    ) -> anyhow::Result<Option<SubscriptionChange>> {
        self.inner.cancel_active(server_id, user_id).await
    }
}

#[tokio::test]
async fn subscription_and_voice_settings_publish_in_commit_order() {
    let mut state = state();
    let owner = register_user(&state, "quality_owner", "quality-owner@example.com").await;
    let owner_id = Uuid::parse_str(&owner.user.id).unwrap();
    let server = state
        .server_store
        .insert_server(&owner_id, "Quality".to_owned())
        .await
        .unwrap();
    state
        .server_store
        .update_server_audio_bitrate(&server.id, &owner_id, 64_000)
        .await
        .unwrap();
    let store = Arc::new(SubscriptionStoreProbe::default());
    state.subscription_store = store.clone();
    let (sender, mut receiver) = mpsc::channel(4);
    state
        .realtime_hub
        .register_stream(
            Uuid::new_v4(),
            RealtimeModule::VoiceChat,
            owner_id,
            EnvelopeSink::websocket(sender),
        )
        .await;

    let create = tokio::spawn({
        let state = state.clone();
        let token = owner.access_token.clone();
        async move {
            create_own_subscription(
                State(state),
                auth_headers(&token),
                Path(server.id.to_string()),
                subscription_request(1_000, None),
            )
            .await
        }
    });
    tokio::time::timeout(Duration::from_secs(1), store.created.notified())
        .await
        .unwrap();
    let mut update = tokio::spawn(async move {
        update_voice_settings(
            &state,
            &owner.access_token,
            server.id.to_string(),
            ServerVoiceSettings {
                audio_bitrate_bps: 24_000,
            },
        )
        .await
    });
    let early_update = tokio::time::timeout(Duration::from_millis(100), &mut update).await;
    store.resume.notify_one();

    assert!(
        early_update.is_err(),
        "настройки голоса обогнали незавершённое изменение подписки"
    );
    assert_eq!(create.await.unwrap().status(), StatusCode::OK);
    assert_eq!(update.await.unwrap().unwrap().audio_bitrate_bps, 24_000);
    for expected in [48_000, 24_000] {
        let event = recv_prepared(&mut receiver).await;
        let bitrate: ServerAudioBitrate = serde_json::from_value(event.payload).unwrap();
        assert_eq!(bitrate.audio_bitrate_bps, expected);
    }
}

#[tokio::test]
async fn create_returns_committed_tier_when_separate_lookup_fails() {
    let (mut state, member, server) = member_fixture("tier_read", "tier-read@example.com").await;
    let store = Arc::new(SubscriptionStoreProbe {
        fail_count_after_creation: true,
        ..Default::default()
    });
    store.resume.notify_one();
    state.subscription_store = store;

    let response = create_own_subscription(
        State(state),
        auth_headers(&member.access_token),
        Path(server.id.to_string()),
        subscription_request(1_000, None),
    )
    .await;

    let tier = response_body(expect_ok(response)).await;
    assert_eq!(tier.active_subscription_count, 1);
    assert_eq!(tier.level, 1);
}

#[tokio::test]
async fn saturated_publication_queue_does_not_mutate_subscriptions() {
    use crate::features::server_subscriptions::{application, error::SubscriptionError};
    use cheenhub_contracts::rest::CreateServerSubscriptionRequest;

    let (state, member, server) =
        super::member_fixture("queue_capacity_member", "queue-capacity-member@example.com").await;
    let mut slots = Vec::new();
    while let Ok(slot) = state.server_quality_changes.try_reserve(server.id) {
        slots.push(slot);
    }
    assert!(!slots.is_empty());
    let request = || CreateServerSubscriptionRequest {
        amount_cents: 1_000,
        currency: Some("RUB".to_owned()),
    };

    let result = application::create_own_subscription(
        &state,
        &member.access_token,
        server.id.to_string(),
        request(),
    )
    .await;
    assert!(matches!(result, Err(SubscriptionError::Internal(_))));
    slots.pop();
    let created = application::create_own_subscription(
        &state,
        &member.access_token,
        server.id.to_string(),
        request(),
    )
    .await
    .unwrap();
    assert_eq!(created.active_subscription_count, 1);
    slots.push(state.server_quality_changes.try_reserve(server.id).unwrap());

    let result =
        application::cancel_own_subscription(&state, &member.access_token, server.id.to_string())
            .await;
    assert!(matches!(result, Err(SubscriptionError::Internal(_))));
    drop(slots);
    let canceled =
        application::cancel_own_subscription(&state, &member.access_token, server.id.to_string())
            .await
            .unwrap();
    assert_eq!(canceled.active_subscription_count, 0);
}

#[tokio::test]
async fn deleted_account_cleanup_does_not_wait_for_pending_publication() {
    use crate::features::server_subscriptions::application;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::Notify;

    let (state, member, server) =
        super::member_fixture("cleanup_queue_member", "cleanup-queue-member@example.com").await;
    let user_id = Uuid::parse_str(&member.user.id).unwrap();
    state
        .subscription_store
        .create_active(server.id, user_id, 1_000, "RUB".into())
        .await
        .unwrap();
    let resume = Arc::new(Notify::new());
    let guard = state.server_quality_changes.lock(server.id).await;
    let pending = state.server_quality_changes.enqueue(
        state.server_quality_changes.try_reserve(server.id).unwrap(),
        {
            let resume = resume.clone();
            async move { resume.notified().await }
        },
    );
    drop(guard);

    let mut slots = Vec::new();
    while let Ok(slot) = state.server_quality_changes.try_reserve(server.id) {
        slots.push(slot);
    }
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        application::cancel_for_deleted_account(&state, &user_id),
    )
    .await;
    resume.notify_one();
    pending.await.unwrap();
    result
        .expect("account cleanup must not await network publication")
        .unwrap();
    assert_eq!(
        state
            .subscription_store
            .count_active_subscriptions(&server.id)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn inaccessible_server_is_rejected_even_when_publication_queue_is_full() {
    use crate::features::server_subscriptions::{application, error::SubscriptionError};
    use cheenhub_contracts::rest::CreateServerSubscriptionRequest;

    let (state, member, _) =
        super::member_fixture("queue_access_member", "queue-access-member@example.com").await;
    let inaccessible = Uuid::new_v4();
    let mut slots = Vec::new();
    while let Ok(slot) = state.server_quality_changes.try_reserve(inaccessible) {
        slots.push(slot);
    }
    assert!(!slots.is_empty());
    let result = application::create_own_subscription(
        &state,
        &member.access_token,
        inaccessible.to_string(),
        CreateServerSubscriptionRequest {
            amount_cents: 1_000,
            currency: Some("RUB".into()),
        },
    )
    .await;
    assert!(matches!(result, Err(SubscriptionError::NotFound(_))));
}
