//! Контекстный хэндл демонстрации экрана.

use std::cell::RefCell;
use std::rc::Rc;

use cheenhub_contracts::ServerLimits;
use dioxus::core::{Runtime, ScopeId};
use dioxus::prelude::*;

use crate::features::toast::ToastHandle;

use super::backend::{
    ScreenShareBackend, ScreenShareCaptureSource, ScreenShareConfig, ScreenShareFrameCallback,
    ScreenShareSession, ScreenShareStartControl, ScreenShareStartRequest, ScreenShareStatus,
};
use super::picker_flow::{
    ScreenShareControlIntent, capture_source_from_selection, screen_share_control_intent,
};
use super::provider_runtime::{next_generation, screen_share_callbacks, status_from_error};
use super::source_picker::ScreenShareSelection;
use super::source_preview;

#[cfg(test)]
mod tests;

/// Контекстный хэндл, используемый функциями, которым нужен захват экрана.
#[derive(Clone)]
pub(crate) struct ScreenShareHandle {
    /// Состояние реально захваченного аудио текущей демонстрации.
    pub(super) audio_state: Signal<super::backend::ScreenShareAudioState>,
    pub(super) provider_scope: ScopeId,
    pub(super) status: Signal<ScreenShareStatus>,
    pub(super) session: Signal<Option<Rc<dyn ScreenShareSession>>>,
    pub(super) generation: Signal<u64>,
    pub(super) start_control: Signal<Option<ScreenShareStartControl>>,
    pub(super) backend: Rc<dyn ScreenShareBackend>,
    pub(super) toast: ToastHandle,
    pub(super) picker_open: Signal<bool>,
    pub(super) last_selection: Signal<Option<ScreenShareSelection>>,
    pub(super) pending_on_frame: Rc<RefCell<Option<ScreenShareFrameCallback>>>,
    /// Серверные лимиты качества; `None` — DM-fallback настройки.
    pub(super) limits: Signal<Option<ServerLimits>>,
    /// Ручной битрейт активного захвата; None означает автоматический режим.
    pub(super) requested_bitrate: Signal<Option<u32>>,
}

impl ScreenShareHandle {
    /// Возвращает актуальные лимиты качества; `None` — DM-fallback настройки.
    pub(crate) fn limits(&self) -> Option<ServerLimits> {
        *self.limits.peek()
    }

    /// Применяет серверные лимиты к активной сессии и будущим запускам.
    pub(crate) fn set_limits(&self, limits: Option<ServerLimits>) {
        let mut stored = self.limits;
        if *stored.peek() == limits {
            return;
        }
        stored.set(limits);
        let active_session = self.session.peek().clone();
        if let Some(session) = active_session {
            let bitrate = effective_bitrate(*self.requested_bitrate.peek(), limits);
            if let Err(error) = session.set_bitrate_bps(bitrate) {
                warn!(%error, bitrate, "failed to update live screen share bitrate");
                self.fail_bitrate_update(session);
            }
        }
        debug!(
            screen_share_bitrate_max_bps = limits.map(|limits| limits.screen_share_bitrate_max_bps),
            "updated screen share quality limits"
        );
    }

    fn fail_bitrate_update(&self, active_session: Rc<dyn ScreenShareSession>) {
        let mut generation = self.generation;
        next_generation(&mut generation);
        let mut session = self.session;
        session.set(None);
        let mut audio_state = self.audio_state;
        audio_state.set(super::backend::ScreenShareAudioState::Off);
        let mut status = self.status;
        let message = "Не удалось изменить качество демонстрации. Запусти её повторно.";
        status.set(ScreenShareStatus::Error(message.to_owned()));
        self.toast.warning(message.to_owned());
        let cleanup = active_session.stop();
        Runtime::current().in_scope(self.provider_scope, || {
            spawn(async move {
                if let Err(error) = cleanup.await {
                    warn!(%error, "failed to stop screen sharing after bitrate update failure");
                }
            });
        });
    }

    /// Возвращает UUID реально активного системного звука демонстрации.
    pub(crate) fn audio_track_id(&self) -> Option<uuid::Uuid> {
        match (self.audio_state)() {
            super::backend::ScreenShareAudioState::Live { track_id, .. } => Some(track_id),
            _ => None,
        }
    }

    /// Проверяет активность UUID без подписки фонового отправителя на Dioxus signal.
    pub(crate) fn audio_track_is_active(&self, track_id: uuid::Uuid) -> bool {
        matches!(&*self.audio_state.peek(), super::backend::ScreenShareAudioState::Live { track_id: active, .. } if *active == track_id)
    }

    /// Забирает очередь аудио текущей сессии; чтение подписывает resource на смену сессии.
    pub(crate) fn take_audio_frames(
        &self,
    ) -> Option<futures_channel::mpsc::Receiver<super::backend::EncodedScreenAudioFrame>> {
        self.session.read().as_ref()?.take_audio_frames()
    }
    /// Запускает демонстрацию экрана с конфигурацией по умолчанию.
    pub(crate) fn start(&self, on_frame: ScreenShareFrameCallback) {
        let mut config = ScreenShareConfig::default().with_limits(self.limits());
        // Автоматический битрейт по умолчанию — это и есть предельная граница уровня.
        config.automatic_bitrate_bps = config.max_bitrate_bps;
        self.start_request(
            ScreenShareStartRequest {
                config,
                source: ScreenShareCaptureSource::PlatformDefault { target: None },
            },
            on_frame,
            None,
        );
    }

    /// Запускает демонстрацию экрана после подтверждённого выбора источника.
    pub(super) fn start_selected(&self, mut selection: ScreenShareSelection) {
        let mut picker_open = self.picker_open;
        picker_open.set(false);
        let Some(on_frame) = self.pending_on_frame.borrow_mut().take() else {
            warn!("screen share picker confirmed without a pending frame callback");
            return;
        };

        let requested_bitrate = (!selection.automatic_bitrate).then_some(selection.bitrate_bps);
        let mut last_selection = self.last_selection;
        last_selection.set(Some(selection.clone()));
        let mut config = ScreenShareConfig::default().with_limits(self.limits());
        let effective = selection.effective_bitrate_bps(config.max_bitrate_bps);
        if requested_bitrate.is_some_and(|requested| requested > effective) {
            debug!(
                selected_bitrate_bps = selection.bitrate_bps,
                max_bitrate_bps = config.max_bitrate_bps,
                "limited screen share selection to current quality"
            );
        }
        selection.bitrate_bps = effective;
        config.automatic_bitrate_bps = effective;
        let source = capture_source_from_selection(&selection);
        self.start_request(
            ScreenShareStartRequest { config, source },
            on_frame,
            requested_bitrate,
        );
    }

    /// Закрывает выбор источника и сбрасывает ожидающее подтверждение.
    ///
    /// Вызов не затрагивает текущий захват. Позднее подтверждение закрытого окна
    /// не запускает новую сессию.
    pub(crate) fn cancel_picker(&self) {
        self.pending_on_frame.borrow_mut().take();
        let mut picker_open = self.picker_open;
        if *picker_open.peek() {
            picker_open.set(false);
            debug!("cancelled pending screen share source selection");
        }
    }

    fn start_request(
        &self,
        request: ScreenShareStartRequest,
        on_frame: ScreenShareFrameCallback,
        requested_bitrate: Option<u32>,
    ) {
        if matches!(
            self.status(),
            ScreenShareStatus::Starting | ScreenShareStatus::Live
        ) {
            return;
        }

        let mut requested = self.requested_bitrate;
        requested.set(requested_bitrate);
        let limits = self.limits;
        let start_limits = *limits.peek();
        let handle = self.clone();
        let backend = self.backend.clone();
        let mut session = self.session;
        let mut status = self.status;
        let mut generation = self.generation;
        let toast = self.toast;
        let provider_scope = self.provider_scope;
        let mut audio_state = self.audio_state;
        audio_state.set(super::backend::ScreenShareAudioState::Off);
        let start_control = ScreenShareStartControl::default();
        let mut pending_start = self.start_control;
        pending_start.set(Some(start_control.clone()));
        let start_generation = next_generation(&mut generation);
        status.set(ScreenShareStatus::Starting);

        info!(source = ?request.source, "starting screen sharing capture");
        let callbacks = screen_share_callbacks(
            on_frame,
            super::provider_runtime::CaptureRuntime {
                session,
                status,
                generation,
                start_generation,
                provider_scope,
                audio_state,
                start_control: start_control.clone(),
                pending_start,
                on_warning: Rc::new(move |message| toast.warning(message.to_owned())),
            },
        );
        let (result_sender, result_receiver) = futures_channel::oneshot::channel::<
            Result<Rc<dyn ScreenShareSession>, super::backend::ScreenShareError>,
        >();
        let result_control = start_control.clone();

        debug!("scheduling screen sharing result handler on provider scope");
        Runtime::current().in_scope(provider_scope, || {
            spawn(async move {
                let Ok(result) = result_receiver.await else {
                    return;
                };
                match result {
                    Ok(next_session) => {
                        if generation() != start_generation {
                            result_control.cancel();
                            return;
                        }
                        if result_control.is_cancelled() {
                            pending_start.set(None);
                            status.set(ScreenShareStatus::Idle);
                            debug!("discarded stopped screen sharing capture before publication");
                            return;
                        }
                        result_control.disarm();
                        pending_start.set(None);
                        let current_limits = *limits.peek();
                        if current_limits != start_limits {
                            let bitrate = effective_bitrate(requested_bitrate, current_limits);
                            if let Err(error) = next_session.set_bitrate_bps(bitrate) {
                                warn!(%error, bitrate, "failed to apply screen share bitrate after startup");
                                handle.fail_bitrate_update(next_session);
                                return;
                            }
                        }
                        session.set(Some(next_session));
                        status.set(ScreenShareStatus::Live);
                        info!("screen sharing capture started");
                    }
                    Err(error) => {
                        if generation() != start_generation {
                            result_control.cancel();
                            return;
                        }
                        result_control.cancel();
                        pending_start.set(None);
                        let next_status = status_from_error(error.clone());
                        warn!(%error, status = ?next_status, "failed to start screen sharing capture");
                        if error.is_unsupported_browser() {
                            toast.warning(error.to_string());
                        } else if !error.is_permission_denied() {
                            toast.warning("Не удалось запустить демонстрацию с выбранными настройками.".to_owned());
                        }
                        session.set(None);
                        status.set(next_status);
                    }
                }
            });
        });

        debug!("scheduling backend capture task on application root scope");
        // getDisplayMedia нельзя отменить. Задача в корневом scope должна дождаться позднего ответа
        // и освободить поток, даже если provider scope уже уничтожен.
        Runtime::current().in_scope(ScopeId::ROOT, || {
            spawn(async move {
                debug!("screen sharing backend task started");
                if start_control.is_cancelled() {
                    debug!("discarded screen sharing task after provider scope was dropped");
                    return;
                }
                debug!("calling screen sharing backend start");
                let result = backend.start(request, callbacks).await;
                deliver_start_result(result, start_control, result_sender).await;
            });
        });
    }

    /// Stops the active screen sharing session.
    pub(crate) fn stop(&self) {
        self.cancel_picker();
        let mut generation = self.generation;
        let stop_generation = next_generation(&mut generation);
        let mut pending_start = self.start_control;
        let pending_control = pending_start.write().take();
        if let Some(control) = pending_control {
            control.cancel();
            info!(
                generation = stop_generation,
                "cancelled pending screen sharing capture"
            );
        }
        let mut audio_state = self.audio_state;
        audio_state.set(super::backend::ScreenShareAudioState::Off);
        let mut session = self.session;
        let active = session.write().take();
        let mut status = self.status;
        status.set(ScreenShareStatus::Idle);
        if let Some(active) = active {
            let cleanup = active.stop();
            info!(
                generation = stop_generation,
                "stopping screen sharing capture"
            );
            Runtime::current().in_scope(self.provider_scope, || {
                spawn(async move {
                    if let Err(error) = cleanup.await {
                        warn!(%error, "failed to stop screen sharing capture cleanly");
                    }
                });
            });
        }
    }

    /// Сообщает UI, что качество выбирается перед системным окном источника.
    pub(super) fn supports_platform_quality_picker(&self) -> bool {
        self.backend.supports_platform_quality_picker()
    }

    /// Toggles screen sharing capture.
    pub(crate) fn toggle(&self, on_frame: ScreenShareFrameCallback) {
        let picker_available =
            source_preview::selection_available() || self.supports_platform_quality_picker();
        match screen_share_control_intent(picker_available, &self.status()) {
            ScreenShareControlIntent::OpenPicker => {
                *self.pending_on_frame.borrow_mut() = Some(on_frame);
                let mut picker_open = self.picker_open;
                picker_open.set(true);
                info!("opened screen share source picker");
            }
            ScreenShareControlIntent::Start => self.start(on_frame),
            ScreenShareControlIntent::Stop => self.stop(),
        }
    }

    /// Returns the current screen sharing status.
    pub(crate) fn status(&self) -> ScreenShareStatus {
        (self.status)()
    }
}

async fn deliver_start_result(
    result: Result<Rc<dyn ScreenShareSession>, super::backend::ScreenShareError>,
    start_control: ScreenShareStartControl,
    result_sender: futures_channel::oneshot::Sender<
        Result<Rc<dyn ScreenShareSession>, super::backend::ScreenShareError>,
    >,
) {
    // Ошибка backend может сама освободить ресурсы и выставить флаг отмены.
    // Актуальность результата определяет поколение операции в provider.
    if start_control.is_cancelled()
        && let Ok(active) = &result
    {
        let cleanup = active.stop();
        let _ = result_sender.send(result);
        if let Err(error) = cleanup.await {
            warn!(%error, "failed to release cancelled screen sharing capture");
        }
        return;
    }
    if let Ok(active) = &result {
        let active = active.clone();
        start_control.register_cleanup(Rc::new(move || {
            drop(active.stop());
        }));
    }
    if let Err(result) = result_sender.send(result) {
        if result.is_ok() {
            start_control.disarm();
            stop_unobserved_session(result).await;
        } else {
            start_control.cancel();
        }
    }
}

async fn stop_unobserved_session(
    result: Result<Rc<dyn ScreenShareSession>, super::backend::ScreenShareError>,
) {
    if let Ok(session) = result
        && let Err(error) = session.stop().await
    {
        warn!(%error, "failed to stop screen sharing capture after its provider disappeared");
    }
}

fn effective_bitrate(requested: Option<u32>, limits: Option<ServerLimits>) -> u32 {
    let max = ScreenShareConfig::default()
        .with_limits(limits)
        .max_bitrate_bps;
    requested.unwrap_or(max).min(max)
}
