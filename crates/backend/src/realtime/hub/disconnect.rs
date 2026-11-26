//! Причины закрытия realtime-транспортов.

use crate::realtime::SERVICE_RESTARTING_CLOSE_CODE;
use tokio::sync::watch;

/// Причина, по которой backend закрывает активный realtime-транспорт.
///
/// Причина определяет код закрытия, который видит клиент: отзыв auth-сессии —
/// это потеря доступа, а плановый рестарт — временная недоступность сервера,
/// после которой клиент должен переподключиться сразу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisconnectReason {
    /// Связанная с транспортом auth-сессия была отозвана.
    AuthSessionRevoked,
    /// Процесс переходит в фазу завершения.
    ServiceRestarting,
    /// Надёжное сообщение не доставлено; необходим новый снимок состояния.
    ReliableDeliveryFailed,
}

impl std::fmt::Display for DisconnectReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::AuthSessionRevoked => "auth_session_revoked",
            Self::ServiceRestarting => "service_restarting",
            Self::ReliableDeliveryFailed => "reliable_delivery_failed",
        };
        formatter.write_str(label)
    }
}

impl DisconnectReason {
    /// Публикует первую причину закрытия вне очереди данных.
    pub(crate) fn request(self, sender: &watch::Sender<Option<Self>>) {
        sender.send_if_modified(|reason| {
            if reason.is_some() {
                return false;
            }
            *reason = Some(self);
            true
        });
    }

    /// Ожидает закрытие, включая ранее опубликованный сигнал.
    pub(crate) async fn wait(receiver: &mut watch::Receiver<Option<Self>>) -> Self {
        receiver
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|reason| *reason)
            .unwrap_or(Self::ServiceRestarting)
    }

    /// Возвращает код закрытия транспорта для этой причины.
    ///
    /// Для отзыва сессии используется 4003 из диапазона WebTransport, для
    /// планового рестарта — 1013 (try again later) по RFC 6455.
    pub(crate) fn close_code(self) -> u32 {
        match self {
            Self::AuthSessionRevoked => 4003,
            Self::ServiceRestarting => SERVICE_RESTARTING_CLOSE_CODE,
            Self::ReliableDeliveryFailed => 1011,
        }
    }

    /// Возвращает текст причины, который получает клиент при закрытии.
    pub(crate) fn close_message(self) -> &'static str {
        match self {
            Self::AuthSessionRevoked => "auth session revoked",
            Self::ServiceRestarting => "backend is shutting down",
            Self::ReliableDeliveryFailed => "reliable delivery failed",
        }
    }
}
