//! Загрузка истории текстового чата.

use std::rc::Rc;
use std::time::Duration;

use cheenhub_contracts::realtime::{RoomHistory, TextChatMessage};
use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::StreamExt;
use futures_util::future::{Either, select};

use crate::features::realtime::{RealtimeConnectionStatus, RealtimeHandle};
use crate::features::runtime::sleep_duration;
use crate::features::server_registry::ServerRegistry;
use crate::features::toast::ToastHandle;

use super::messages::prepend_messages;
use super::realtime;
use super::scroll::{ScrollCommand, capture_scroll_position};

/// Общий предел ожидания начальной истории и восстановления загруженного диапазона.
pub(super) const INITIAL_HISTORY_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone)]
pub(super) struct HistoryTarget {
    pub(super) realtime: RealtimeHandle,
    pub(super) registry: ServerRegistry,
    pub(super) server_id: String,
    pub(super) room_id: String,
}

impl HistoryTarget {
    /// Применяет назначения авторов страницы, если за время запроса роли не изменились.
    pub(super) fn absorb_author_roles(&self, generation: u64, history: &RoomHistory) {
        let author_ids = history
            .messages
            .iter()
            .map(|message| message.author_user_id.clone())
            .collect::<Vec<_>>();
        self.registry.absorb_author_roles(
            &self.server_id,
            generation,
            &author_ids,
            &history.author_role_ids,
        );
    }
}

#[derive(Clone, Copy)]
pub(super) struct HistoryState {
    pub(super) messages: Signal<Vec<TextChatMessage>>,
    /// Локальный журнал редакций и удалений для согласования всех входящих снимков.
    pub(super) changes: Signal<super::message_changes::MessageChanges>,
    pub(super) appearing_message_ids: Signal<Vec<String>>,
    pub(super) has_more: Signal<bool>,
    pub(super) initial_loading: Signal<bool>,
    pub(super) initial_error: Signal<Option<String>>,
    pub(super) toast: ToastHandle,
    pub(super) older_loading: Signal<bool>,
    pub(super) older_error: Signal<Option<String>>,
    pub(super) list_element: Signal<Option<Rc<MountedData>>>,
    /// Признак чтения последних сообщений для сохранения прокрутки при reconnect.
    pub(super) is_near_bottom: Signal<bool>,
    pub(super) pending_scroll: Signal<Option<ScrollCommand>>,
    /// Реестр смонтированных сообщений текущего списка.
    pub(super) anchor_elements: super::scroll_anchor_runtime::AnchorElements,
}

pub(super) fn load_initial_history(target: HistoryTarget, mut state: HistoryState) {
    if *state.initial_loading.peek() || *state.older_loading.peek() {
        return;
    }
    state.initial_loading.set(true);
    spawn(async move {
        if (state.messages)().is_empty() {
            load_initial_history_async(target, state).await;
        } else {
            super::history_refresh::refresh_history(target, state).await;
        }
    });
}

async fn load_initial_history_async(target: HistoryTarget, mut state: HistoryState) {
    state.initial_loading.set(true);
    state.initial_error.set(None);
    let server_id = target.server_id.clone();
    let room_id = target.room_id.clone();
    let generation = target.registry.author_role_generation(&server_id);
    let history_request =
        realtime::load_room_history(&target.realtime, server_id.clone(), room_id.clone(), None)
            .boxed_local();
    let timeout = sleep_duration(INITIAL_HISTORY_TIMEOUT).boxed_local();

    match select(history_request, timeout).await {
        Either::Left((Ok(history), _)) => {
            info!(
                server_id = %server_id,
                room_id = %room_id,
                messages = history.messages.len(),
                has_more = history.has_more,
                "loaded initial text chat history"
            );
            target.absorb_author_roles(generation, &history);
            let mut messages = history.messages;
            for live in (state.messages)() {
                if let Some(saved) = messages.iter_mut().find(|saved| saved.id == live.id) {
                    super::message_changes::merge_message_edit(saved, &live);
                } else {
                    messages.push(live);
                }
            }
            state.changes.write().reconcile(&mut messages);
            messages.sort_by(super::history_refresh::compare_message);
            state.messages.set(messages);
            state.appearing_message_ids.set(Vec::new());
            state.has_more.set(history.has_more);
            state.pending_scroll.set(Some(ScrollCommand::Bottom));
        }
        Either::Left((Err(error), _)) => {
            warn!(
                %error,
                server_id = %server_id,
                room_id = %room_id,
                "failed to load initial text chat history"
            );
            state.initial_error.set(Some(error.to_string()));
        }
        Either::Right(((), _)) => {
            warn!(
                server_id = %server_id,
                room_id = %room_id,
                timeout_ms = INITIAL_HISTORY_TIMEOUT.as_millis(),
                "initial text chat history load timed out"
            );
            state.initial_error.set(Some(
                "История сообщений не загрузилась вовремя. Попробуй ещё раз.".to_owned(),
            ));
        }
    }
    state.initial_loading.set(false);
}

pub(super) fn load_initial_history_when_connected(target: HistoryTarget, mut state: HistoryState) {
    state.initial_loading.set(true);
    state.initial_error.set(None);
    let mut statuses = target.realtime.subscribe_connection_status();
    spawn(async move {
        let mut logged_wait = false;
        while let Some(status) = statuses.next().await {
            match status {
                RealtimeConnectionStatus::Connected(_) => {
                    info!(
                        server_id = %target.server_id,
                        room_id = %target.room_id,
                        "loading initial text chat history after realtime connected"
                    );
                    if (state.messages)().is_empty() {
                        load_initial_history_async(target.clone(), state).await;
                    } else {
                        super::history_refresh::refresh_history(target.clone(), state).await;
                    }
                    logged_wait = false;
                }
                RealtimeConnectionStatus::ConnectingWebTransport
                | RealtimeConnectionStatus::ConnectingWebSocketFallback
                | RealtimeConnectionStatus::Disconnected
                    if !logged_wait =>
                {
                    logged_wait = true;
                    debug!(
                        server_id = %target.server_id,
                        room_id = %target.room_id,
                        "waiting for realtime connection before loading initial text chat history"
                    );
                }
                RealtimeConnectionStatus::ConnectingWebTransport
                | RealtimeConnectionStatus::ConnectingWebSocketFallback
                | RealtimeConnectionStatus::Disconnected => {}
            }
        }

        warn!(
            server_id = %target.server_id,
            room_id = %target.room_id,
            "realtime status subscription closed before initial text chat history load"
        );
        let error = "Не удалось дождаться соединения. Попробуй ещё раз.";
        if state.messages.peek().is_empty() {
            state.initial_error.set(Some(error.to_owned()));
        } else {
            state.toast.error(error);
        }
        state.initial_loading.set(false);
    });
}

pub(super) fn load_older_history(target: HistoryTarget, mut state: HistoryState) {
    if (state.older_loading)() || !(state.has_more)() {
        return;
    }
    let Some(before_message_id) = (state.messages)().first().map(|message| message.id.clone())
    else {
        return;
    };

    state.older_loading.set(true);
    state.older_error.set(None);
    spawn(async move {
        let before_scroll = match state.list_element.cloned() {
            Some(element) => capture_scroll_position(element).await,
            None => None,
        };

        let generation = target.registry.author_role_generation(&target.server_id);
        match realtime::load_room_history(
            &target.realtime,
            target.server_id.clone(),
            target.room_id.clone(),
            Some(before_message_id),
        )
        .await
        {
            Ok(history) => {
                target.absorb_author_roles(generation, &history);
                prepend_messages(&mut state.messages, state.changes, history.messages);
                state.has_more.set(history.has_more);
                if let Some((offset_y, height)) = before_scroll {
                    state
                        .pending_scroll
                        .set(Some(ScrollCommand::Preserve { offset_y, height }));
                }
            }
            Err(error) => state.older_error.set(Some(error.to_string())),
        }
        state.older_loading.set(false);
    });
}
