//! Адаптер WebSocket-резерва для realtime.

use std::{collections::HashMap, time::Duration};

use anyhow::{Context, anyhow};
use axum::{
    extract::{
        State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    response::IntoResponse,
};
use cheenhub_contracts::media::MediaDatagram;
use cheenhub_contracts::realtime::{RealtimeEnvelope, RealtimeModule};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::features::auth::application as auth_application;
use crate::state::AppState;

use super::hub::DisconnectReason;
use super::protocol::validate_envelope;
use super::sink::{DatagramSink, EnvelopeSink, WebSocketOutbound};
use super::{control, datagram, router};

const AUTHENTICATION_TIMEOUT: Duration = Duration::from_secs(10);
const OUTBOUND_QUEUE_CAPACITY: usize = 256;
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// Обновляет HTTP-запрос до соединения WebSocket-резерва для realtime.
pub(crate) async fn upgrade(
    State(state): State<AppState>,
    upgrade: WebSocketUpgrade,
) -> impl IntoResponse {
    if crate::lifecycle::lifecycle().is_draining() {
        return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let session_id = Uuid::new_v4();
    info!(%session_id, "received WebSocket realtime fallback request");
    upgrade
        .on_upgrade(move |socket| handle_socket(state, session_id, socket))
        .into_response()
}

async fn handle_socket(state: AppState, session_id: Uuid, socket: WebSocket) {
    let lifecycle = crate::lifecycle::lifecycle();
    let Some(_session_guard) = lifecycle.track_realtime_session() else {
        let mut socket = socket;
        let _ = socket
            .send(Message::Close(Some(CloseFrame {
                code: super::SERVICE_RESTARTING_CLOSE_CODE as u16,
                reason: DisconnectReason::ServiceRestarting.close_message().into(),
            })))
            .await;
        return;
    };
    let (mut socket_sender, mut socket_receiver) = socket.split();
    let (outbound_sender, mut outbound_receiver) = mpsc::channel(OUTBOUND_QUEUE_CAPACITY);
    let (disconnect_signal, mut writer_disconnect) = watch::channel(None);
    let envelope_sink =
        EnvelopeSink::websocket(outbound_sender.clone()).with_disconnect(disconnect_signal.clone());
    let writer_signal = disconnect_signal.clone();
    let writer = tokio::spawn(async move {
        let close_reason = loop {
            let outbound = tokio::select! {
                biased;
                reason = DisconnectReason::wait(&mut writer_disconnect) => break Some(reason),
                message = outbound_receiver.recv() => message,
            };
            let Some(outbound) = outbound else {
                break None;
            };
            let message = match outbound {
                WebSocketOutbound::Envelope(envelope) => match serde_json::to_string(&envelope) {
                    Ok(json) => Message::Text(json.into()),
                    Err(error) => {
                        warn!(%session_id, %error, "failed to encode WebSocket realtime envelope");
                        DisconnectReason::ReliableDeliveryFailed.request(&writer_signal);
                        break Some(DisconnectReason::ReliableDeliveryFailed);
                    }
                },
                WebSocketOutbound::PreparedEnvelope(text) => Message::Text(text),
                WebSocketOutbound::Datagram(bytes) => Message::Binary(bytes),
            };
            let result = tokio::select! {
                biased;
                reason = DisconnectReason::wait(&mut writer_disconnect) => break Some(reason),
                result = socket_sender.send(message) => result,
            };
            if let Err(error) = result {
                debug!(%session_id, %error, "WebSocket realtime fallback writer closed");
                DisconnectReason::ReliableDeliveryFailed.request(&writer_signal);
                break None;
            }
        };
        if let Some(reason) = close_reason {
            let close = CloseFrame {
                code: reason.close_code() as u16,
                reason: reason.close_message().into(),
            };
            if !matches!(
                timeout(
                    CLOSE_TIMEOUT,
                    socket_sender.send(Message::Close(Some(close)))
                )
                .await,
                Ok(Ok(()))
            ) {
                debug!(%session_id, %reason, "could not flush WebSocket close frame");
            }
        }
    });

    let mut stream_ids = HashMap::new();
    let mut last_slow_datagram_dispatch_warning_at = None;
    let result = async {
        let authentication = async {
            let envelope = read_next_envelope(&mut socket_receiver)
                .await?
                .ok_or_else(|| anyhow!("websocket closed before authentication"))?;
            control::authenticate_session(&state, &envelope_sink, envelope).await
        };
        let authentication_result = tokio::select! {
            biased;
            _ = lifecycle.wait_for_draining() => {
                DisconnectReason::ServiceRestarting.request(&disconnect_signal);
                return Ok(());
            }
            result = timeout(AUTHENTICATION_TIMEOUT, authentication) => result,
        };
        let user = match authentication_result {
            Ok(result) => result?,
            Err(_) => {
                warn!(
                    %session_id,
                    timeout_seconds = AUTHENTICATION_TIMEOUT.as_secs(),
                    "истёк таймаут первичной аутентификации WebSocket realtime-сессии"
                );
                return Ok(());
            }
        };
        let Some(authenticated) = user else {
            info!(%session_id, "closing unauthorized WebSocket realtime fallback session");
            return Ok(());
        };
        let user = authenticated.user;
        let auth_session_id = authenticated.auth_session_id;
        let user_id = Uuid::parse_str(&user.id).context("authenticated user id is not a uuid")?;
        info!(%session_id, %user_id, %auth_session_id, "authenticated WebSocket realtime fallback session");
        let mut disconnect = state
            .realtime_hub
            .register_session_with_disconnect(
                session_id,
                user_id,
                auth_session_id,
                DatagramSink::websocket(outbound_sender.clone()),
                disconnect_signal.clone(),
            )
            .await;
        if !auth_application::auth_session_is_active(&state, &auth_session_id).await? {
            warn!(
                %session_id,
                %user_id,
                %auth_session_id,
                "closing WebSocket realtime transport whose auth session was revoked during registration"
            );
            state
                .realtime_hub
                .disconnect_auth_session(&auth_session_id)
                .await;
            return Ok(());
        }

        loop {
            let message = tokio::select! {
                biased;
                _ = lifecycle.wait_for_draining() => {
                    DisconnectReason::ServiceRestarting.request(&disconnect_signal);
                    break;
                }
                reason = DisconnectReason::wait(&mut disconnect) => {
                    info!(
                        %session_id,
                        %user_id,
                        %auth_session_id,
                        ?reason,
                        "closing WebSocket realtime transport after disconnect request"
                    );
                    break;
                }
                message = socket_receiver.next() => message,
            };
            let Some(message) = message else {
                break;
            };
            match message.context("failed to read WebSocket realtime message")? {
                Message::Text(text) => {
                    let envelope = serde_json::from_slice::<RealtimeEnvelope>(text.as_bytes())
                        .context("failed to decode WebSocket realtime envelope")?;
                    handle_envelope(
                        &state,
                        &user,
                        &user_id,
                        session_id,
                        &envelope_sink,
                        &mut stream_ids,
                        envelope,
                    )
                    .await?;
                }
                Message::Binary(bytes) => match MediaDatagram::decode(&bytes) {
                    Ok(datagram) => {
                        datagram::dispatch_with_warnings(
                            &state,
                            session_id,
                            user_id,
                            datagram,
                            &mut last_slow_datagram_dispatch_warning_at,
                        )
                        .await;
                    }
                    Err(error) => {
                        debug!(
                            %session_id,
                            %user_id,
                            %error,
                            bytes = bytes.len(),
                            "dropping invalid WebSocket fallback media datagram"
                        );
                    }
                },
                Message::Close(_) => break,
                Message::Ping(_) | Message::Pong(_) => {}
            }
        }

        Ok::<(), anyhow::Error>(())
    }
    .await;

    drop(socket_receiver);
    cleanup_streams(&state, session_id, &stream_ids).await;
    if let Err(error) = result {
        warn!(
            %session_id,
            %error,
            "WebSocket realtime fallback session ended with error"
        );
    }
    state.realtime_hub.unregister_session(session_id).await;
    drop(envelope_sink);
    drop(outbound_sender);
    let mut writer = writer;
    match timeout(CLOSE_TIMEOUT * 2, &mut writer).await {
        Ok(Err(error)) => {
            debug!(%session_id, %error, "WebSocket realtime writer task ended unexpectedly")
        }
        Err(_) => {
            writer.abort();
            let _ = writer.await;
            debug!(%session_id, "aborted stalled WebSocket writer during cleanup");
        }
        Ok(Ok(())) => {}
    }
}

async fn read_next_envelope(
    socket_receiver: &mut futures_util::stream::SplitStream<WebSocket>,
) -> anyhow::Result<Option<RealtimeEnvelope>> {
    while let Some(message) = socket_receiver.next().await {
        match message.context("failed to read WebSocket realtime authentication message")? {
            Message::Text(text) => {
                return serde_json::from_slice(text.as_bytes())
                    .map(Some)
                    .context("failed to decode WebSocket realtime authentication envelope");
            }
            Message::Binary(bytes) => {
                return serde_json::from_slice(&bytes)
                    .map(Some)
                    .context("failed to decode WebSocket realtime authentication envelope");
            }
            Message::Close(_) => return Ok(None),
            Message::Ping(_) | Message::Pong(_) => {}
        }
    }

    Ok(None)
}

async fn handle_envelope(
    state: &AppState,
    user: &cheenhub_contracts::rest::AuthUser,
    user_id: &Uuid,
    session_id: Uuid,
    send: &EnvelopeSink,
    stream_ids: &mut HashMap<RealtimeModule, Uuid>,
    envelope: RealtimeEnvelope,
) -> anyhow::Result<()> {
    validate_envelope(&envelope)?;
    let module = envelope.module;
    let stream_id = stream_id_for_module(state, user_id, send, stream_ids, module).await;
    router::dispatch(state, user, user_id, stream_id, session_id, send, envelope).await
}

async fn stream_id_for_module(
    state: &AppState,
    user_id: &Uuid,
    send: &EnvelopeSink,
    stream_ids: &mut HashMap<RealtimeModule, Uuid>,
    module: RealtimeModule,
) -> Uuid {
    if module == RealtimeModule::Control {
        return Uuid::nil();
    }
    if let Some(stream_id) = stream_ids.get(&module) {
        return *stream_id;
    }

    let stream_id = Uuid::new_v4();
    stream_ids.insert(module, stream_id);
    state
        .realtime_hub
        .register_stream(stream_id, module, *user_id, send.clone())
        .await;
    debug!(
        %stream_id,
        ?module,
        %user_id,
        "bound WebSocket fallback realtime virtual stream"
    );

    stream_id
}

async fn cleanup_streams(
    state: &AppState,
    session_id: Uuid,
    stream_ids: &HashMap<RealtimeModule, Uuid>,
) {
    for (module, stream_id) in stream_ids {
        state.realtime_hub.unregister_stream(*stream_id).await;
        router::cleanup_stream(state, *module, *stream_id).await;
        debug!(
            %session_id,
            %stream_id,
            ?module,
            "cleaned up WebSocket fallback realtime virtual stream"
        );
    }
}

#[cfg(test)]
mod tests;
