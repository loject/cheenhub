//! Жизненный цикл наблюдения за тарифом на постоянном realtime-потоке.

use cheenhub_contracts::realtime::{
    RealtimeKind, RealtimeModule, RejectionCode, ServerKind, ServerTierWatch,
};
use dioxus::prelude::*;
use futures_util::{
    FutureExt, StreamExt,
    future::{Either, select},
};
use uuid::Uuid;

use crate::features::realtime::{RealtimeConnectionStatus, RealtimeHandle};
use crate::features::runtime::sleep_ms;

/// Актуальность тарифа, подтверждённая регистрацией наблюдателя.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features::server_settings) enum TierWatchState {
    /// Ожидается подтверждение или восстановление связи.
    Syncing,
    /// Сервер подтвердил доставку начального снимка.
    Current,
    /// Регистрация отклонена; требуется повторная попытка.
    Stale,
}

/// Регистрирует наблюдателя и возвращает состояние синхронизации и задачу для повторной попытки.
pub(in crate::features::server_settings) fn use_server_tier_watch(
    realtime: RealtimeHandle,
    server_id: String,
) -> (Signal<TierWatchState>, UseFuture) {
    let mut watch_state = use_signal(|| TierWatchState::Syncing);
    let watch_id = use_hook(Uuid::new_v4);
    let cleanup_realtime = realtime.clone();
    let cleanup_server_id = server_id.clone();
    use_drop(move || {
        let Ok(server_id) = Uuid::parse_str(&cleanup_server_id) else {
            return;
        };
        if !matches!(
            cleanup_realtime.connection_status(),
            RealtimeConnectionStatus::Connected(_)
        ) {
            return;
        }
        dioxus::core::Runtime::current().spawn(dioxus::core::ScopeId::ROOT, async move {
            if let Err(error) = cleanup_realtime
                .send_reliable(
                    RealtimeModule::Server,
                    RealtimeKind::Server(ServerKind::UnwatchServerTier),
                    ServerTierWatch {
                        server_id,
                        watch_id: Some(watch_id),
                    },
                )
                .await
            {
                debug!(%error, %server_id, "failed to remove server tier watch");
            }
        });
    });
    let task = use_future(move || {
        let realtime = realtime.clone();
        let server_id = server_id.clone();
        async move {
            watch_state.set(TierWatchState::Syncing);
            let Ok(server_id) = Uuid::parse_str(&server_id) else {
                watch_state.set(TierWatchState::Stale);
                return;
            };
            let statuses = realtime.subscribe_connection_status();
            let stream_realtime = realtime.clone();
            let closures = realtime
                .subscribe_stream_closed(RealtimeModule::Server)
                .map(move |()| {
                    debug!(%server_id, "restoring server tier watch after stream closure");
                    stream_realtime.connection_status()
                });
            let mut statuses = futures_util::stream::select(statuses, closures);
            let mut status = statuses.next().await;
            'connection: while let Some(current) = status {
                watch_state.set(TierWatchState::Syncing);
                let mut retry_delay = 1_000;
                if matches!(current, RealtimeConnectionStatus::Connected(_)) {
                    while matches!(
                        realtime.connection_status(),
                        RealtimeConnectionStatus::Connected(_)
                    ) {
                        let result: Result<(), _> = realtime
                            .request_cached(
                                RealtimeModule::Server,
                                RealtimeKind::Server(ServerKind::WatchServerTier),
                                ServerTierWatch {
                                    server_id,
                                    watch_id: Some(watch_id),
                                },
                            )
                            .await;
                        let delay = match result {
                            Ok(()) => {
                                if matches!(
                                    realtime.connection_status(),
                                    RealtimeConnectionStatus::Connected(_)
                                ) {
                                    watch_state.set(TierWatchState::Current);
                                    debug!(%server_id, "server tier watch is current");
                                }
                                break;
                            }
                            Err(error) => {
                                warn!(%error, %server_id, "failed to register server tier watch");
                                if !should_retry_watch(error.rejection_code()) {
                                    watch_state.set(TierWatchState::Stale);
                                    break;
                                }
                                let delay = retry_delay;
                                retry_delay = (retry_delay * 2).min(15_000);
                                delay
                            }
                        };
                        if let Either::Left((next, _)) =
                            select(statuses.next(), sleep_ms(delay).boxed_local()).await
                        {
                            status = next;
                            continue 'connection;
                        }
                    }
                }
                status = statuses.next().await;
            }
            watch_state.set(TierWatchState::Stale);
        }
    });
    (watch_state, task)
}

fn should_retry_watch(code: Option<RejectionCode>) -> bool {
    matches!(code, None | Some(RejectionCode::InternalError))
}

#[cfg(test)]
mod tests;
