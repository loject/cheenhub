use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use bytes::Bytes;
use cheenhub_contracts::realtime::{NetworkKind, RealtimeKind, RealtimeModule};
use dashmap::DashMap;
use serde::{Serialize, Serializer};
use uuid::Uuid;

use super::{RealtimeHub, RealtimeStream};
use crate::realtime::sink::{DatagramSink, EnvelopeSink, WebSocketOutbound};

struct CountingPayload(Arc<AtomicUsize>);

impl Serialize for CountingPayload {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.fetch_add(1, Ordering::SeqCst);
        serializer.serialize_str("one serialization")
    }
}

#[tokio::test]
async fn fanout_serializes_payload_once_for_multiple_recipients() {
    let hub = RealtimeHub::default();
    let first_stream = Uuid::new_v4();
    let second_stream = Uuid::new_v4();
    let (first_sender, mut first_receiver) = tokio::sync::mpsc::channel(1);
    let (second_sender, mut second_receiver) = tokio::sync::mpsc::channel(1);
    for (stream_id, sender) in [(first_stream, first_sender), (second_stream, second_sender)] {
        hub.register_stream(
            stream_id,
            RealtimeModule::Network,
            Uuid::new_v4(),
            EnvelopeSink::websocket(sender),
        )
        .await;
    }

    let count = Arc::new(AtomicUsize::new(0));
    hub.fanout_to_streams(
        RealtimeModule::Network,
        &Uuid::new_v4(),
        RealtimeKind::Network(NetworkKind::Ping),
        &[first_stream, second_stream],
        CountingPayload(count.clone()),
    )
    .await;

    assert_eq!(count.load(Ordering::SeqCst), 1);
    for receiver in [&mut first_receiver, &mut second_receiver] {
        let Ok(WebSocketOutbound::PreparedEnvelope(text)) = receiver.try_recv() else {
            panic!("событие должно попасть в очередь каждого получателя");
        };
        let envelope: cheenhub_contracts::realtime::RealtimeEnvelope =
            serde_json::from_str(text.as_str()).expect("корректный общий конверт");
        assert_eq!(envelope.payload, serde_json::json!("one serialization"));
    }
}

#[test]
fn stream_registry_is_sharded_by_stream_id() {
    fn assert_sharded_registry(_: &DashMap<Uuid, RealtimeStream>) {}

    assert_sharded_registry(&RealtimeHub::default().streams);
}

#[tokio::test]
async fn stream_registry_filters_module_and_ignores_duplicate_registration() {
    let hub = RealtimeHub::default();
    let stream_id = Uuid::new_v4();
    let other_stream_id = Uuid::new_v4();
    let user_id = Uuid::new_v4();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
    let (other_sender, mut other_receiver) = tokio::sync::mpsc::channel(2);

    hub.register_stream(
        stream_id,
        cheenhub_contracts::realtime::RealtimeModule::Network,
        user_id,
        crate::realtime::EnvelopeSink::websocket(sender),
    )
    .await;
    hub.register_stream(
        other_stream_id,
        cheenhub_contracts::realtime::RealtimeModule::TextChat,
        Uuid::new_v4(),
        crate::realtime::EnvelopeSink::websocket(other_sender),
    )
    .await;
    let (duplicate_sender, _duplicate_receiver) = tokio::sync::mpsc::channel(1);
    hub.register_stream(
        stream_id,
        cheenhub_contracts::realtime::RealtimeModule::TextChat,
        Uuid::new_v4(),
        crate::realtime::EnvelopeSink::websocket(duplicate_sender),
    )
    .await;

    let recipients = hub.module_recipients(cheenhub_contracts::realtime::RealtimeModule::Network);
    assert_eq!(recipients.len(), 1);
    assert_eq!(recipients[0].stream_id, stream_id);
    assert_eq!(recipients[0].user_id, user_id);
    assert_eq!(
        hub.module_recipients(cheenhub_contracts::realtime::RealtimeModule::TextChat)
            .len(),
        1
    );

    hub.fanout_to_streams(
        cheenhub_contracts::realtime::RealtimeModule::Network,
        &Uuid::nil(),
        cheenhub_contracts::realtime::RealtimeKind::Network(
            cheenhub_contracts::realtime::NetworkKind::Ping,
        ),
        &[stream_id, stream_id, other_stream_id, Uuid::new_v4()],
        cheenhub_contracts::realtime::Ping { sent_at_ms: 7 },
    )
    .await;

    assert!(matches!(
        receiver.try_recv(),
        Ok(WebSocketOutbound::PreparedEnvelope(_))
    ));
    assert!(receiver.try_recv().is_err());
    assert!(other_receiver.try_recv().is_err());

    hub.unregister_stream(stream_id).await;
    assert!(
        hub.module_recipients(cheenhub_contracts::realtime::RealtimeModule::Network)
            .is_empty()
    );
}

#[tokio::test]
async fn presence_remains_online_until_last_session_closes() {
    let hub = RealtimeHub::default();
    let user_id = Uuid::new_v4();
    let first_session_id = Uuid::new_v4();
    let second_session_id = Uuid::new_v4();
    let mut events = hub.subscribe_session_activity().await;
    assert!(!hub.session_activity_for_user(user_id).await.online);

    for session_id in [first_session_id, second_session_id] {
        let (sender, _receiver) = tokio::sync::mpsc::channel(1);
        hub.register_session(
            session_id,
            user_id,
            Uuid::new_v4(),
            DatagramSink::websocket(sender),
        )
        .await;
    }
    assert!(hub.session_activity_for_user(user_id).await.online);
    let online = events.try_recv().expect("first connection emits online");
    assert_eq!(online.user_id, user_id);
    assert!(online.activity.online);
    assert!(events.try_recv().is_err());

    hub.unregister_session(first_session_id).await;
    assert!(hub.session_activity_for_user(user_id).await.online);
    assert!(events.try_recv().is_err());

    let before_disconnect = chrono::Utc::now();
    hub.unregister_session(second_session_id).await;
    let offline = events.try_recv().expect("last connection emits offline");
    assert!(!offline.activity.online);
    assert!(
        offline
            .activity
            .last_seen_at
            .is_some_and(|at| at >= before_disconnect)
    );
    assert!(!hub.session_activity_for_user(user_id).await.online);
}

#[tokio::test]
async fn revoked_sessions_emit_offline_once() {
    let hub = RealtimeHub::default();
    let user_id = Uuid::new_v4();
    let mut events = hub.subscribe_session_activity().await;
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    hub.register_session(
        Uuid::new_v4(),
        user_id,
        Uuid::new_v4(),
        DatagramSink::websocket(sender),
    )
    .await;
    let _ = events.try_recv().expect("online transition");

    assert_eq!(hub.disconnect_user_sessions(&user_id).await, 1);
    assert!(
        !events
            .try_recv()
            .expect("offline transition")
            .activity
            .online
    );
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn session_registry_revokes_one_auth_session_without_offlining_its_other_session() {
    let registry = super::session_registry::SessionRegistry::default();
    let user_id = Uuid::new_v4();
    let first_auth_session_id = Uuid::new_v4();
    let second_auth_session_id = Uuid::new_v4();
    let first_session_id = Uuid::new_v4();
    let second_session_id = Uuid::new_v4();
    let mut events = registry.subscribe_activity().await;

    for (session_id, auth_session_id) in [
        (first_session_id, first_auth_session_id),
        (second_session_id, second_auth_session_id),
    ] {
        let (sender, _receiver) = tokio::sync::mpsc::channel(1);
        registry
            .register_session(
                session_id,
                user_id,
                auth_session_id,
                DatagramSink::websocket(sender),
            )
            .await;
    }
    assert!(
        events
            .try_recv()
            .expect("online transition")
            .activity
            .online
    );
    assert!(events.try_recv().is_err());

    assert_eq!(
        registry
            .disconnect_auth_session(&first_auth_session_id)
            .await,
        1
    );
    assert!(registry.get(&first_session_id).is_none());
    assert!(registry.get(&second_session_id).is_some());
    assert!(registry.activity_for_user(user_id).await.online);
    assert!(events.try_recv().is_err());

    registry.unregister_session(second_session_id).await;
    assert!(!registry.activity_for_user(user_id).await.online);
    assert!(
        !events
            .try_recv()
            .expect("offline transition")
            .activity
            .online
    );
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn session_registry_ignores_duplicate_registration_for_presence_counting() {
    let registry = super::session_registry::SessionRegistry::default();
    let user_id = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    let auth_session_id = Uuid::new_v4();
    let mut events = registry.subscribe_activity().await;

    for _ in 0..2 {
        let (sender, _receiver) = tokio::sync::mpsc::channel(1);
        registry
            .register_session(
                session_id,
                user_id,
                auth_session_id,
                DatagramSink::websocket(sender),
            )
            .await;
    }
    assert!(registry.get(&session_id).is_some());
    assert!(
        events
            .try_recv()
            .expect("online transition")
            .activity
            .online
    );
    assert!(events.try_recv().is_err());

    registry.unregister_session(session_id).await;
    assert!(!registry.activity_for_user(user_id).await.online);
    assert!(
        !events
            .try_recv()
            .expect("offline transition")
            .activity
            .online
    );
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn datagram_fanout_sends_only_to_requested_sessions() {
    let hub = RealtimeHub::default();
    let selected_session_id = Uuid::new_v4();
    let other_session_id = Uuid::new_v4();
    let (selected_sender, mut selected_receiver) = tokio::sync::mpsc::channel(1);
    let (other_sender, mut other_receiver) = tokio::sync::mpsc::channel(1);

    hub.register_session(
        selected_session_id,
        Uuid::new_v4(),
        Uuid::new_v4(),
        DatagramSink::websocket(selected_sender),
    )
    .await;
    hub.register_session(
        other_session_id,
        Uuid::new_v4(),
        Uuid::new_v4(),
        DatagramSink::websocket(other_sender),
    )
    .await;

    hub.fanout_datagram_to_sessions_except(
        &[selected_session_id],
        Uuid::nil(),
        Bytes::from_static(b"frame"),
    )
    .await;

    assert!(matches!(
        selected_receiver.try_recv(),
        Ok(WebSocketOutbound::Datagram(bytes)) if bytes == Bytes::from_static(b"frame")
    ));
    assert!(other_receiver.try_recv().is_err());
}

#[tokio::test]
async fn datagram_fanout_does_not_echo_to_the_sender() {
    let hub = RealtimeHub::default();
    let sender_session_id = Uuid::new_v4();
    let recipient_session_id = Uuid::new_v4();
    let (sender, mut sender_receiver) = tokio::sync::mpsc::channel(1);
    let (recipient, mut recipient_receiver) = tokio::sync::mpsc::channel(1);

    hub.register_session(
        sender_session_id,
        Uuid::new_v4(),
        Uuid::new_v4(),
        DatagramSink::websocket(sender),
    )
    .await;
    hub.register_session(
        recipient_session_id,
        Uuid::new_v4(),
        Uuid::new_v4(),
        DatagramSink::websocket(recipient),
    )
    .await;

    hub.fanout_datagram_to_sessions_except(
        &[sender_session_id, recipient_session_id],
        sender_session_id,
        Bytes::from_static(b"frame"),
    )
    .await;

    assert!(sender_receiver.try_recv().is_err());
    assert!(matches!(
        recipient_receiver.try_recv(),
        Ok(WebSocketOutbound::Datagram(bytes)) if bytes == Bytes::from_static(b"frame")
    ));
}

#[tokio::test]
async fn reliable_fanout_invalidates_only_transport_with_full_queue() {
    use crate::realtime::sink::{EnvelopeSink, WebSocketOutbound};
    use cheenhub_contracts::realtime::{NetworkKind, Ping, RealtimeKind, RealtimeModule};
    let hub = super::RealtimeHub::default();
    let (slow_sender, _slow_receiver) = tokio::sync::mpsc::channel(1);
    slow_sender
        .try_send(WebSocketOutbound::Datagram(bytes::Bytes::new()))
        .unwrap();
    let (healthy_sender, mut healthy_receiver) = tokio::sync::mpsc::channel(1);
    let (slow_signal, slow_disconnect) = tokio::sync::watch::channel(None);
    let (healthy_signal, healthy_disconnect) = tokio::sync::watch::channel(None);
    let slow_id = uuid::Uuid::new_v4();
    let healthy_id = uuid::Uuid::new_v4();
    let user_id = uuid::Uuid::new_v4();
    hub.register_stream(
        slow_id,
        RealtimeModule::Network,
        user_id,
        EnvelopeSink::websocket(slow_sender).with_disconnect(slow_signal),
    )
    .await;
    hub.register_stream(
        healthy_id,
        RealtimeModule::Network,
        user_id,
        EnvelopeSink::websocket(healthy_sender).with_disconnect(healthy_signal),
    )
    .await;

    hub.fanout_to_streams(
        RealtimeModule::Network,
        &uuid::Uuid::nil(),
        RealtimeKind::Network(NetworkKind::Ping),
        &[slow_id, healthy_id],
        Ping { sent_at_ms: 42 },
    )
    .await;

    assert_eq!(
        *slow_disconnect.borrow(),
        Some(super::DisconnectReason::ReliableDeliveryFailed)
    );
    assert_eq!(*healthy_disconnect.borrow(), None);
    assert!(matches!(
        healthy_receiver.try_recv(),
        Ok(WebSocketOutbound::PreparedEnvelope(_))
    ));
}

#[tokio::test]
async fn invalidating_stream_requests_transport_reconnect_only_for_target() {
    let hub = RealtimeHub::default();
    let target = Uuid::new_v4();
    let other = Uuid::new_v4();
    let (target_signal, target_disconnect) = tokio::sync::watch::channel(None);
    let (other_signal, other_disconnect) = tokio::sync::watch::channel(None);
    let (target_sender, _target_receiver) = tokio::sync::mpsc::channel(1);
    let (other_sender, _other_receiver) = tokio::sync::mpsc::channel(1);
    hub.register_stream(
        target,
        RealtimeModule::Server,
        Uuid::new_v4(),
        EnvelopeSink::websocket(target_sender).with_disconnect(target_signal),
    )
    .await;
    hub.register_stream(
        other,
        RealtimeModule::Server,
        Uuid::new_v4(),
        EnvelopeSink::websocket(other_sender).with_disconnect(other_signal),
    )
    .await;

    hub.invalidate_stream(&target);

    assert_eq!(
        *target_disconnect.borrow(),
        Some(super::DisconnectReason::ReliableDeliveryFailed)
    );
    assert_eq!(*other_disconnect.borrow(), None);
}
