//! Проверки начального снимка и независимого снятия наблюдателей тарифа.

use super::*;
use crate::features::server_subscriptions::realtime::{
    broadcast_server_tier_changed, handle_watch,
};
use cheenhub_contracts::realtime::ServerTierWatch;

#[tokio::test]
async fn closing_one_watch_preserves_other_observer_on_same_stream() {
    let (state, member, server) =
        member_fixture("tier_watch_member", "tier-watch-member@example.com").await;
    let user_id = Uuid::parse_str(&member.user.id).unwrap();
    let stream_id = Uuid::new_v4();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(16);
    let sink = EnvelopeSink::websocket(sender);
    state
        .realtime_hub
        .register_stream(stream_id, RealtimeModule::Server, user_id, sink.clone())
        .await;
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    for watch_id in [first, second] {
        let request_id = Uuid::new_v4();
        handle_watch(
            &state,
            &user_id,
            stream_id,
            &sink,
            RealtimeEnvelope::new(
                RealtimeModule::Server,
                RealtimeKind::Server(ServerKind::WatchServerTier),
                Some(request_id),
                ServerTierWatch {
                    server_id: server.id,
                    watch_id: Some(watch_id),
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();
        let initial = recv_watch_envelope(&mut receiver).await;
        assert_eq!(
            initial.kind,
            RealtimeKind::Server(ServerKind::ServerTierChanged)
        );
        let tier: ServerTierChanged = serde_json::from_value(initial.payload).unwrap();
        assert_eq!(tier.server_id, server.id.to_string());
        assert_eq!(tier.level, 0);
        assert_eq!(
            tier.stored_audio_bitrate_bps,
            Some(
                state
                    .server_store
                    .find_server(&server.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .audio_bitrate_bps
            )
        );
        assert_eq!(
            tier.quality_revision,
            Some(state.server_quality_changes.revision())
        );
        let ready = recv_watch_envelope(&mut receiver).await;
        assert_eq!(
            ready.kind,
            RealtimeKind::Server(ServerKind::ServerTierWatchReady)
        );
        assert_eq!(ready.request_id, Some(request_id));
    }
    for (watch_id, remains) in [(first, true), (second, false)] {
        handle_watch(
            &state,
            &user_id,
            stream_id,
            &sink,
            RealtimeEnvelope::new(
                RealtimeModule::Server,
                RealtimeKind::Server(ServerKind::UnwatchServerTier),
                None,
                ServerTierWatch {
                    server_id: server.id,
                    watch_id: Some(watch_id),
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();
        let tier =
            crate::features::server_subscriptions::application::tier_for_server(&state, &server.id)
                .await
                .unwrap();
        broadcast_server_tier_changed(
            &state,
            &server.id,
            &tier,
            32_000,
            state.server_quality_changes.revision(),
        )
        .await;
        if remains {
            assert_eq!(
                recv_prepared(&mut receiver).await.kind,
                RealtimeKind::Server(ServerKind::ServerTierChanged)
            );
        } else {
            assert!(matches!(
                receiver.try_recv(),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty)
            ));
        }
    }
}

async fn recv_watch_envelope(
    receiver: &mut tokio::sync::mpsc::Receiver<WebSocketOutbound>,
) -> RealtimeEnvelope {
    match tokio::time::timeout(std::time::Duration::from_secs(2), receiver.recv())
        .await
        .unwrap()
        .unwrap()
    {
        WebSocketOutbound::PreparedEnvelope(text) => serde_json::from_str(text.as_str()).unwrap(),
        WebSocketOutbound::Envelope(envelope) => envelope,
        _ => panic!("ожидался конверт realtime"),
    }
}

#[tokio::test]
async fn watch_limit_rejects_new_observers_but_allows_duplicate_and_reuse() {
    let (state, member, server) =
        member_fixture("watch_limit_member", "watch-limit-member@example.com").await;
    let user_id = Uuid::parse_str(&member.user.id).unwrap();
    let stream_id = Uuid::new_v4();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(4);
    let sink = EnvelopeSink::websocket(sender);
    state
        .realtime_hub
        .register_stream(stream_id, RealtimeModule::Server, user_id, sink.clone())
        .await;
    let ids: Vec<_> = (0..64).map(|_| Uuid::new_v4()).collect();
    let extra = Uuid::new_v4();
    for (watch_id, accepted) in ids
        .iter()
        .copied()
        .map(|id| (id, true))
        .chain([(ids[0], true), (extra, false)])
    {
        let request_id = Uuid::new_v4();
        handle_watch(
            &state,
            &user_id,
            stream_id,
            &sink,
            RealtimeEnvelope::new(
                RealtimeModule::Server,
                RealtimeKind::Server(ServerKind::WatchServerTier),
                Some(request_id),
                ServerTierWatch {
                    server_id: server.id,
                    watch_id: Some(watch_id),
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();
        let response = recv_watch_envelope(&mut receiver).await;
        if accepted {
            assert_eq!(
                response.kind,
                RealtimeKind::Server(ServerKind::ServerTierChanged)
            );
            let ready = recv_watch_envelope(&mut receiver).await;
            assert_eq!(
                ready.kind,
                RealtimeKind::Server(ServerKind::ServerTierWatchReady)
            );
            assert_eq!(ready.request_id, Some(request_id));
        } else {
            let rejection: cheenhub_contracts::realtime::Rejected =
                serde_json::from_value(response.payload).unwrap();
            assert_eq!(
                rejection.code,
                cheenhub_contracts::realtime::RejectionCode::BadRequest
            );
            assert_eq!(response.request_id, Some(request_id));
        }
    }
    assert!(
        state
            .realtime_hub
            .set_server_watch(stream_id, server.id, ids[0], false)
    );
    assert!(
        state
            .realtime_hub
            .set_server_watch(stream_id, server.id, extra, true)
    );
    assert!(
        !state
            .realtime_hub
            .set_server_watch(stream_id, server.id, Uuid::new_v4(), true)
    );
}
