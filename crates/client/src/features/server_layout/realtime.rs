//! Поддерживает отдельную подписку персональной конфигурации после реконнекта.

use super::state::LayoutState;
use crate::features::{
    realtime::{RealtimeConnectionStatus, RealtimeHandle},
    runtime::sleep_ms,
};
use cheenhub_contracts::{
    realtime::{RealtimeKind, RealtimeModule, ServerLayoutKind},
    server_layout::LayoutSnapshot,
};
use dioxus::prelude::*;
use futures_util::{
    FutureExt, StreamExt,
    future::{Either, select},
};

pub(super) fn use_subscription(mut state: LayoutState, on_refresh_catalog: EventHandler<()>) {
    let realtime = use_context::<RealtimeHandle>();
    let event_realtime = realtime.clone();
    use_future(move || {
        let mut events = event_realtime.subscribe_events();
        async move {
            while let Some(event) = events.next().await {
                if event.module != RealtimeModule::ServerLayout {
                    continue;
                }
                match event.kind {
                    RealtimeKind::ServerLayout(ServerLayoutKind::ServerLayoutChanged) => {
                        match serde_json::from_value::<LayoutSnapshot>(event.payload) {
                            Ok(snapshot) => state.accept_event(snapshot).await,
                            Err(error) => warn!(%error, "invalid server layout snapshot event"),
                        }
                    }
                    RealtimeKind::ServerLayout(ServerLayoutKind::ServerLayoutInvalidated) => {
                        debug!("server layout snapshot invalidated; requesting REST reload");
                        state.retry();
                    }
                    RealtimeKind::ServerLayout(ServerLayoutKind::ServerLayoutMembershipChanged) => {
                        on_refresh_catalog.call(());
                        state.retry();
                    }
                    _ => {}
                }
            }
        }
    });
    use_future(move || {
        let realtime = realtime.clone();
        async move {
            let statuses = realtime.subscribe_connection_status();
            let closure_realtime = realtime.clone();
            let closures = realtime
                .subscribe_stream_closed(RealtimeModule::ServerLayout)
                .map(move |()| closure_realtime.connection_status());
            let mut statuses = futures_util::stream::select(statuses, closures);
            let mut status = statuses.next().await;
            'connection: while let Some(current) = status {
                state.disconnected();
                state.subscription_error.set(
                    if matches!(current, RealtimeConnectionStatus::Connected(_)) {
                        None
                    } else {
                        Some(
                            "Нет соединения. Порядок серверов обновится после подключения."
                                .to_owned(),
                        )
                    },
                );
                let mut delay = 1_000;
                if matches!(current, RealtimeConnectionStatus::Connected(_)) {
                    while matches!(
                        realtime.connection_status(),
                        RealtimeConnectionStatus::Connected(_)
                    ) {
                        let result: Result<(), _> = realtime
                            .request(
                                RealtimeModule::ServerLayout,
                                RealtimeKind::ServerLayout(ServerLayoutKind::ServerLayoutSubscribe),
                                (),
                            )
                            .await;
                        match result {
                            Ok(()) => {
                                if matches!(
                                    realtime.connection_status(),
                                    RealtimeConnectionStatus::Connected(_)
                                ) {
                                    state.subscription_error.set(None);
                                    state.ready.set(true);
                                    state.retry();
                                    on_refresh_catalog.call(());
                                    debug!("server layout subscription ready");
                                }
                                break;
                            }
                            Err(error) => {
                                warn!(%error, "failed to subscribe to server layout events");
                                state.subscription_error.set(Some("Не удалось подключить синхронизацию порядка. Повторяем подключение.".to_owned()));
                            }
                        }
                        if let Either::Left((next, _)) =
                            select(statuses.next(), sleep_ms(delay).boxed_local()).await
                        {
                            status = next;
                            continue 'connection;
                        }
                        delay = (delay * 2).min(15_000);
                    }
                }
                status = statuses.next().await;
            }
            state.disconnected();
            state
                .subscription_error
                .set(Some("Синхронизация порядка недоступна.".to_owned()));
        }
    });
}
