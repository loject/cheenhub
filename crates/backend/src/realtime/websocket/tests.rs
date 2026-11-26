//! Проверки независимого от очереди сигнала закрытия WebSocket.

use super::*;

#[tokio::test]
async fn disconnect_signal_is_visible_when_outbound_queue_is_full() {
    let (sender, _receiver) = mpsc::channel(1);
    sender
        .try_send(WebSocketOutbound::Datagram(bytes::Bytes::new()))
        .unwrap();
    let (signal, mut receiver) = watch::channel(None);
    DisconnectReason::ReliableDeliveryFailed.request(&signal);
    assert_eq!(
        DisconnectReason::wait(&mut receiver).await,
        DisconnectReason::ReliableDeliveryFailed
    );
    assert_eq!(DisconnectReason::ReliableDeliveryFailed.close_code(), 1011);
    assert_eq!(sender.capacity(), 0);
}

#[tokio::test]
async fn first_disconnect_reason_is_preserved() {
    let (signal, mut receiver) = watch::channel(None);
    DisconnectReason::AuthSessionRevoked.request(&signal);
    DisconnectReason::ReliableDeliveryFailed.request(&signal);
    assert_eq!(
        DisconnectReason::wait(&mut receiver).await,
        DisconnectReason::AuthSessionRevoked
    );
}
