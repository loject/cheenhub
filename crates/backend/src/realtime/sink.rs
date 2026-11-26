//! Исходящие приемники realtime для поддерживаемых транспортов.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, anyhow};
use axum::extract::ws::Utf8Bytes;
use bytes::Bytes;
use cheenhub_contracts::realtime::{RealtimeEnvelope, RealtimeKind, RealtimeModule};
use serde::Serialize;
use tokio::sync::{Mutex, mpsc, watch};
use tokio::time::timeout;
use tracing::warn;
use web_transport::{SendStream, Session};

use super::{framing, hub::DisconnectReason};

const RELIABLE_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Исходящее сообщение, записываемое адаптером realtime WebSocket.
pub(crate) enum WebSocketOutbound {
    /// Надежный realtime-конверт, закодированный как текстовое сообщение WebSocket.
    Envelope(RealtimeEnvelope),
    /// Один раз сериализованный текстовый конверт для fanout.
    PreparedEnvelope(Utf8Bytes),
    /// Байты медиадатаграммы, закодированные как двоичное сообщение WebSocket.
    Datagram(Bytes),
}

/// Отправитель надёжных конвертов и сигнал недействительности транспорта.
#[derive(Clone)]
pub(crate) struct EnvelopeSink {
    transport: EnvelopeTransport,
    disconnect: Option<watch::Sender<Option<DisconnectReason>>>,
}

#[derive(Clone)]
enum EnvelopeTransport {
    WebTransport(Arc<Mutex<SendStream>>),
    WebSocket(mpsc::Sender<WebSocketOutbound>),
}

/// Конкретный отправитель датаграмм для медиа-сообщений realtime.
#[derive(Clone)]
pub(crate) enum DatagramSink {
    /// Датаграммы сессии WebTransport.
    WebTransport(Arc<Session>),
    /// Двоичный писатель WebSocket-резерва.
    WebSocket(mpsc::Sender<WebSocketOutbound>),
}

/// Общий неизменяемый пакет для надежной рассылки по двум транспортам.
pub(crate) struct PreparedEnvelope {
    websocket_text: Utf8Bytes,
    webtransport_frame: Bytes,
}

impl PreparedEnvelope {
    /// Сериализует конверт и готовит оба транспортных представления один раз.
    pub(crate) fn new<T: Serialize>(
        module: RealtimeModule,
        kind: RealtimeKind,
        payload: T,
    ) -> anyhow::Result<Self> {
        let envelope = RealtimeEnvelope::new(module, kind, None, payload)
            .context("failed to build realtime fanout envelope")?;
        let json =
            serde_json::to_vec(&envelope).context("failed to encode realtime fanout envelope")?;
        let webtransport_frame = framing::prepare_frame(&json)?;
        let websocket_text = Utf8Bytes::try_from(Bytes::from(json))
            .context("serialized realtime envelope is not UTF-8")?;
        Ok(Self {
            websocket_text,
            webtransport_frame,
        })
    }
}

impl EnvelopeSink {
    /// Оборачивает надёжный поток WebTransport.
    pub(crate) fn webtransport(send: Arc<Mutex<SendStream>>) -> Self {
        Self {
            transport: EnvelopeTransport::WebTransport(send),
            disconnect: None,
        }
    }

    /// Оборачивает писатель WebSocket.
    pub(crate) fn websocket(sender: mpsc::Sender<WebSocketOutbound>) -> Self {
        Self {
            transport: EnvelopeTransport::WebSocket(sender),
            disconnect: None,
        }
    }

    /// Привязывает отправитель к общему сигналу закрытия сессии.
    pub(crate) fn with_disconnect(
        mut self,
        disconnect: watch::Sender<Option<DisconnectReason>>,
    ) -> Self {
        self.disconnect = Some(disconnect);
        self
    }

    /// Возвращает имя транспорта для диагностики.
    pub(crate) fn transport_name(&self) -> &'static str {
        match &self.transport {
            EnvelopeTransport::WebTransport(_) => "webtransport",
            EnvelopeTransport::WebSocket(_) => "websocket",
        }
    }

    /// Помечает транспорт недействительным при потере надёжного сообщения.
    pub(crate) fn invalidate(&self) {
        if let Some(disconnect) = &self.disconnect {
            DisconnectReason::ReliableDeliveryFailed.request(disconnect);
        }
    }

    /// Отправляет надёжный конверт либо инициирует отключение при ошибке.
    pub(crate) async fn send_envelope(&self, envelope: &RealtimeEnvelope) -> anyhow::Result<()> {
        self.reliable_write(async {
            match &self.transport {
                EnvelopeTransport::WebTransport(send) => {
                    framing::write_envelope(send, envelope).await
                }
                EnvelopeTransport::WebSocket(sender) => sender
                    .try_send(WebSocketOutbound::Envelope(envelope.clone()))
                    .map_err(queue_error),
            }
        })
        .await
    }

    /// Рассылает подготовленный конверт без повторной сериализации.
    pub(crate) async fn send_prepared_envelope(
        &self,
        prepared: &PreparedEnvelope,
    ) -> anyhow::Result<()> {
        self.reliable_write(async {
            match &self.transport {
                EnvelopeTransport::WebTransport(send) => {
                    framing::write_prepared_frame(send, &prepared.webtransport_frame).await
                }
                EnvelopeTransport::WebSocket(sender) => sender
                    .try_send(WebSocketOutbound::PreparedEnvelope(
                        prepared.websocket_text.clone(),
                    ))
                    .map_err(queue_error),
            }
        })
        .await
    }

    async fn reliable_write(
        &self,
        write: impl std::future::Future<Output = anyhow::Result<()>>,
    ) -> anyhow::Result<()> {
        if self
            .disconnect
            .as_ref()
            .is_some_and(|signal| signal.borrow().is_some())
        {
            return Err(anyhow!("realtime transport is closing"));
        }
        let result = match timeout(RELIABLE_WRITE_TIMEOUT, write).await {
            Ok(result) => result,
            Err(_) => Err(anyhow!("realtime reliable write timed out")),
        };
        if let Err(error) = &result {
            warn!(transport = self.transport_name(), %error, "reliable realtime delivery failed; invalidating transport");
            self.invalidate();
        }
        result
    }
}

fn queue_error(error: mpsc::error::TrySendError<WebSocketOutbound>) -> anyhow::Error {
    match error {
        mpsc::error::TrySendError::Full(_) => anyhow!("websocket realtime outbound queue is full"),
        mpsc::error::TrySendError::Closed(_) => anyhow!("websocket realtime writer is closed"),
    }
}

impl DatagramSink {
    /// Оборачивает сессию WebTransport.
    pub(crate) fn webtransport(session: Session) -> Self {
        Self::WebTransport(Arc::new(session))
    }

    /// Оборачивает писатель WebSocket-резерва.
    pub(crate) fn websocket(sender: mpsc::Sender<WebSocketOutbound>) -> Self {
        Self::WebSocket(sender)
    }

    /// Отправляет одну медиадатаграмму через активный транспорт.
    pub(crate) async fn send_datagram(&self, bytes: Bytes) -> anyhow::Result<()> {
        match self {
            Self::WebTransport(session) => session
                .send_datagram(bytes)
                .await
                .context("failed to send WebTransport datagram"),
            // Медиадатаграммы не задерживают общий fanout из-за медленного WebSocket-клиента.
            Self::WebSocket(sender) => match sender.try_send(WebSocketOutbound::Datagram(bytes)) {
                Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => Ok(()),
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    Err(anyhow!("websocket realtime writer is closed"))
                }
            },
        }
    }
}

#[cfg(test)]
mod tests;
