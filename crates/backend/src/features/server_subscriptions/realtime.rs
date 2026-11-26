//! Realtime-адаптер подписок сервера.

use cheenhub_contracts::ServerTierResponse;
use cheenhub_contracts::realtime::{
    RealtimeEnvelope, RealtimeKind, RealtimeModule, RejectionCode, ServerKind, ServerTierChanged,
    ServerTierWatch,
};
use uuid::Uuid;

use crate::features::servers::application::user_has_server_access;
use crate::features::servers::realtime::filter_server_recipients;
use crate::realtime::EnvelopeSink;
use crate::realtime::protocol::{
    decode_payload, require_request_id, send_rejection, write_envelope,
};
use crate::state::AppState;

/// Включает или снимает подписку текущего потока на события тарифа сервера.
pub(crate) async fn handle_watch(
    state: &AppState,
    user_id: &Uuid,
    stream_id: Uuid,
    send: &EnvelopeSink,
    envelope: RealtimeEnvelope,
) -> anyhow::Result<()> {
    let scope: ServerTierWatch = decode_payload(&envelope)?;
    let watch_id = scope.watch_id.unwrap_or(Uuid::nil());
    if envelope.kind == RealtimeKind::Server(ServerKind::UnwatchServerTier) {
        state
            .realtime_hub
            .set_server_watch(stream_id, scope.server_id, watch_id, false);
        return Ok(());
    }
    let request_id = require_request_id(&envelope)?;
    match user_has_server_access(state, user_id, &scope.server_id).await {
        Ok(true) => {}
        Ok(false) => {
            tracing::debug!(%user_id, server_id = %scope.server_id, "rejected tier watch before queue admission");
            return send_rejection(
                send,
                Some(request_id),
                RejectionCode::Unauthorized,
                "Нет доступа к серверу.",
            )
            .await;
        }
        Err(error) => {
            tracing::warn!(%error, %user_id, server_id = %scope.server_id, "failed to authorize tier watch before queue admission");
            return send_rejection(
                send,
                Some(request_id),
                RejectionCode::InternalError,
                "Не удалось проверить доступ к серверу.",
            )
            .await;
        }
    }
    let slot = match state
        .server_quality_changes
        .try_reserve_user(scope.server_id, *user_id)
    {
        Ok(slot) => slot,
        Err(_) => {
            return send_rejection(
                send,
                Some(request_id),
                RejectionCode::InternalError,
                "Не удалось загрузить тариф сервера. Попробуй ещё раз.",
            )
            .await;
        }
    };
    // Начальный снимок и последующие изменения публикуются в одном порядке.
    let quality = state.server_quality_changes.lock(scope.server_id).await;
    match user_has_server_access(state, user_id, &scope.server_id).await {
        Ok(true) => {}
        Ok(false) => {
            tracing::debug!(%stream_id, %user_id, server_id = %scope.server_id, "rejected server tier watch");
            drop(quality);
            return send_rejection(
                send,
                Some(request_id),
                RejectionCode::Unauthorized,
                "Нет доступа к серверу.",
            )
            .await;
        }
        Err(error) => {
            tracing::warn!(%stream_id, %user_id, server_id = %scope.server_id, %error, "failed to authorize server tier watch");
            drop(quality);
            return send_rejection(
                send,
                Some(request_id),
                RejectionCode::InternalError,
                "Не удалось проверить доступ к серверу.",
            )
            .await;
        }
    }
    let tier = match super::application::tier_for_server(state, &scope.server_id).await {
        Ok(tier) => tier,
        Err(error) => {
            tracing::warn!(%error, server_id = %scope.server_id, "failed to load initial server tier");
            drop(quality);
            return send_rejection(
                send,
                Some(request_id),
                RejectionCode::InternalError,
                "Не удалось загрузить тариф сервера.",
            )
            .await;
        }
    };
    let stored_audio_bitrate_bps = match state.server_store.find_server(&scope.server_id).await {
        Ok(Some(server)) => server.audio_bitrate_bps,
        Ok(None) => {
            drop(quality);
            return send_rejection(
                send,
                Some(request_id),
                RejectionCode::Unauthorized,
                "Нет доступа к серверу.",
            )
            .await;
        }
        Err(error) => {
            tracing::warn!(%error, server_id = %scope.server_id, "failed to load initial server audio bitrate");
            drop(quality);
            return send_rejection(
                send,
                Some(request_id),
                RejectionCode::InternalError,
                "Не удалось загрузить качество сервера.",
            )
            .await;
        }
    };
    let revision = state.server_quality_changes.revision();
    // Регистрацию и начальный снимок ставим после уже сохранённых изменений.
    // Последующие изменения попадут в очередь после этого снимка.
    let state = state.clone();
    let send = send.clone();
    let user_id = *user_id;
    let server_id = scope.server_id;
    let queue_state = state.clone();
    let publication = queue_state.server_quality_changes.enqueue(slot, async move {
        if !user_has_server_access(&state, &user_id, &server_id).await? {
            return send_rejection(&send, Some(request_id), RejectionCode::Unauthorized, "Нет доступа к серверу.").await;
        }
        if !state.realtime_hub.set_server_watch(stream_id, server_id, watch_id, true) {
            tracing::debug!(%stream_id, %user_id, %server_id, "rejected server tier watch registration");
            return send_rejection(&send, Some(request_id), RejectionCode::BadRequest, "Не удалось добавить наблюдателя за тарифом.").await;
        }
        write_envelope(
            &send,
            RealtimeModule::Server,
            RealtimeKind::Server(ServerKind::ServerTierChanged),
            None,
            ServerTierChanged {
                server_id: server_id.to_string(),
                level: tier.level,
                active_subscription_count: tier.active_subscription_count,
                limits: tier.limits,
                stored_audio_bitrate_bps: Some(stored_audio_bitrate_bps),
                quality_revision: Some(revision),
            },
        ).await?;
        write_envelope(&send, RealtimeModule::Server, RealtimeKind::Server(ServerKind::ServerTierWatchReady), Some(request_id), ()).await
    });
    drop(quality);
    publication.await?
}

/// Рассылает снимок тарифа и сохранённого битрейта подписанным потокам участников сервера.
///
/// Все значения должны быть захвачены под блокировкой качества одной ревизии.
pub(crate) async fn broadcast_server_tier_changed(
    state: &AppState,
    server_id: &Uuid,
    tier: &ServerTierResponse,
    stored_audio_bitrate_bps: u32,
    revision: u64,
) {
    let candidates = state
        .realtime_hub
        .watching_recipients(RealtimeModule::Server, server_id);
    let recipients =
        filter_server_recipients(state, RealtimeModule::Server, server_id, candidates).await;
    let stream_ids = recipients
        .iter()
        .map(|recipient| recipient.stream_id)
        .collect::<Vec<_>>();

    tracing::debug!(
        server_id = %server_id,
        level = tier.level,
        active_subscription_count = tier.active_subscription_count,
        recipients = stream_ids.len(),
        stored_audio_bitrate_bps,
        revision,
        "broadcasting server tier changed"
    );

    state
        .realtime_hub
        .fanout_to_streams(
            RealtimeModule::Server,
            server_id,
            RealtimeKind::Server(ServerKind::ServerTierChanged),
            &stream_ids,
            ServerTierChanged {
                server_id: server_id.to_string(),
                level: tier.level,
                active_subscription_count: tier.active_subscription_count,
                limits: tier.limits,
                stored_audio_bitrate_bps: Some(stored_audio_bitrate_bps),
                quality_revision: Some(revision),
            },
        )
        .await;
}
