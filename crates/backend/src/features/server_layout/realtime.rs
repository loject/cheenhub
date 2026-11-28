//! Подписка на изменения конфигурации и адресная доставка снимков.

use crate::{
    realtime::{
        EnvelopeSink,
        protocol::{require_request_id, send_rejection, write_envelope},
    },
    state::AppState,
};
use cheenhub_contracts::{
    realtime::{RealtimeEnvelope, RealtimeKind, RealtimeModule, RejectionCode, ServerLayoutKind},
    server_layout::{LayoutSnapshot, MAX_LAYOUT_BYTES},
};
use uuid::Uuid;

/// Регистрирует поток подписки; право доступа определяется аутентификацией транспорта.
///
/// # Errors
/// Ошибка записи ответа в поток или отсутствие идентификатора запроса.
pub(crate) async fn handle(
    user_id: &Uuid,
    send: &EnvelopeSink,
    envelope: RealtimeEnvelope,
) -> anyhow::Result<()> {
    match envelope.kind {
        RealtimeKind::ServerLayout(ServerLayoutKind::ServerLayoutSubscribe) => {
            let request_id = require_request_id(&envelope)?;
            tracing::debug!(%user_id, "subscribed server layout realtime stream");
            write_envelope(
                send,
                RealtimeModule::ServerLayout,
                RealtimeKind::ServerLayout(ServerLayoutKind::ServerLayoutReady),
                Some(request_id),
                (),
            )
            .await
        }
        _ => {
            send_rejection(
                send,
                envelope.request_id,
                RejectionCode::BadRequest,
                "Unsupported server layout request.",
            )
            .await
        }
    }
}

/// Рассылает снимок или компактный сигнал обновления только владельцу конфигурации.
/// Большой каталог сохраняет все ссылки, но не перегружает общий realtime-транспорт.
pub(super) async fn publish(state: &AppState, user_id: Uuid, snapshot: &LayoutSnapshot) {
    let payload = match serde_json::to_value(snapshot).and_then(|value| {
        let size = serde_json::to_vec(&value)?.len();
        Ok((value, size))
    }) {
        Ok((value, size)) if size <= MAX_LAYOUT_BYTES => Some(value),
        Ok((_, size)) => {
            tracing::debug!(%user_id, revision = snapshot.layout.revision, size, "large server layout snapshot requires REST reload");
            None
        }
        Err(error) => {
            tracing::warn!(%user_id, %error, "failed to encode server layout snapshot; requesting REST reload");
            None
        }
    };
    let (kind, payload) = match payload {
        Some(value) => (ServerLayoutKind::ServerLayoutChanged, value),
        None => (
            ServerLayoutKind::ServerLayoutInvalidated,
            serde_json::Value::Null,
        ),
    };
    let recipients = state
        .realtime_hub
        .fanout_to_user_streams(
            RealtimeModule::ServerLayout,
            RealtimeKind::ServerLayout(kind),
            &[user_id],
            payload,
        )
        .await;
    tracing::debug!(%user_id, revision = snapshot.layout.revision, ?kind, recipients, "published server layout update");
}

/// Сообщает устройствам пользователя о необходимости обновить каталог серверов.
pub(super) async fn membership_changed(state: &AppState, user_id: Uuid) {
    state
        .realtime_hub
        .fanout_to_user_streams(
            RealtimeModule::ServerLayout,
            RealtimeKind::ServerLayout(ServerLayoutKind::ServerLayoutMembershipChanged),
            &[user_id],
            (),
        )
        .await;
}
