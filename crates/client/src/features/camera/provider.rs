//! Контекстный хэндл камеры.

use std::rc::Rc;

use cheenhub_contracts::ServerLimits;
use dioxus::core::Runtime;
use dioxus::prelude::*;

use crate::features::toast::ToastHandle;

use super::backend::{
    CameraBackend, CameraConfig, CameraFrameCallback, CameraSession, CameraStatus,
};
use super::provider_runtime::{camera_callbacks, next_generation, status_from_error};

/// Контекстный хэндл, используемый функциями, которым нужен захват камеры.
#[derive(Clone)]
pub(crate) struct CameraHandle {
    pub(super) status: Signal<CameraStatus>,
    pub(super) session: Signal<Option<Rc<dyn CameraSession>>>,
    pub(super) generation: Signal<u64>,
    pub(super) provider_scope: ScopeId,
    pub(super) start_control: Signal<Option<super::backend::CameraStartControl>>,
    pub(super) backend: Rc<dyn CameraBackend>,
    pub(super) toast: ToastHandle,
    /// Серверные лимиты качества; `None` — DM-fallback настройки.
    pub(super) limits: Signal<Option<ServerLimits>>,
}

impl CameraHandle {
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
            let bitrate = CameraConfig::default()
                .with_limits(limits)
                .preset
                .bitrate_bps;
            if let Err(error) = session.set_bitrate_bps(bitrate) {
                warn!(%error, bitrate, "failed to update live camera bitrate");
                self.fail_bitrate_update(session);
            }
        }
        debug!(
            camera_bitrate_max_bps = limits.map(|limits| limits.camera_bitrate_max_bps),
            "updated camera quality limits"
        );
    }

    fn fail_bitrate_update(&self, active_session: Rc<dyn CameraSession>) {
        let mut generation = self.generation;
        next_generation(&mut generation);
        let mut session = self.session;
        session.set(None);
        let mut status = self.status;
        let message = "Не удалось изменить качество камеры. Включи камеру повторно.";
        status.set(CameraStatus::Error(message.to_owned()));
        self.toast.warning(message.to_owned());
        let cleanup = active_session.stop();
        spawn(async move {
            if let Err(error) = cleanup.await {
                warn!(%error, "failed to stop camera after bitrate update failure");
            }
        });
    }

    /// Запускает захват камеры с конфигурацией по умолчанию.
    pub(crate) fn start(&self, on_frame: CameraFrameCallback) {
        if matches!(self.status(), CameraStatus::Starting | CameraStatus::Live) {
            return;
        }

        let backend = self.backend.clone();
        let mut session = self.session;
        let mut status = self.status;
        let mut generation = self.generation;
        let toast = self.toast;
        let handle = self.clone();
        let config_limits = self.limits();
        let limits = self.limits;
        let start_generation = next_generation(&mut generation);
        let control = super::backend::CameraStartControl::default();
        let mut pending_start = self.start_control;
        pending_start.set(Some(control.clone()));
        let result_control = control.clone();
        let (sender, receiver) = futures_channel::oneshot::channel();
        status.set(CameraStatus::Starting);

        info!("starting camera capture");
        let callbacks = Runtime::current().in_scope(self.provider_scope, || {
            camera_callbacks(
                on_frame,
                session,
                status,
                generation,
                start_generation,
                pending_start,
                control.clone(),
            )
        });
        Runtime::current().in_scope(ScopeId::ROOT, || {
            spawn(async move {
                if control.is_cancelled() {
                    return;
                }
                let result = backend
                    .start(
                        CameraConfig::default().with_limits(config_limits),
                        callbacks,
                    )
                    .await;
                if let Ok(active) = &result {
                    let active = active.clone();
                    control.register_cleanup(move || {
                        drop(active.stop());
                    });
                }
                if let Err(Ok(active)) = sender.send(result)
                    && let Err(error) = active.stop().await
                {
                    warn!(%error, "failed to stop unobserved camera capture");
                }
            })
        });
        Runtime::current().in_scope(self.provider_scope, || spawn(async move {
            let Ok(result) = receiver.await else { return; };
            // Освобождение ресурсов при ошибке не отменяет обработку актуального результата.
            match result {
                Ok(next_session) => {
                    if generation() != start_generation {
                        if let Err(error) = next_session.stop().await {
                            warn!(%error, "failed to stop stale camera capture after start");
                        }
                        return;
                    }
                    if result_control.is_cancelled() {
                        pending_start.set(None);
                        status.set(CameraStatus::Idle);
                        debug!("discarded stopped camera capture before publication");
                        return;
                    }
                    let current_limits = *limits.peek();
                    if current_limits != config_limits {
                        let bitrate = CameraConfig::default()
                            .with_limits(current_limits)
                            .preset
                            .bitrate_bps;
                        if let Err(error) = next_session.set_bitrate_bps(bitrate) {
                            warn!(%error, bitrate, "failed to apply camera bitrate after startup");
                            result_control.disarm();
                            pending_start.set(None);
                            handle.fail_bitrate_update(next_session);
                            return;
                        }
                    }
                    result_control.disarm();
                    pending_start.set(None);
                    session.set(Some(next_session));
                    status.set(CameraStatus::Live);
                    info!("camera capture started");
                }
                Err(error) => {
                    if generation() != start_generation {
                        return;
                    }
                    result_control.cancel();
                    pending_start.set(None);
                    let next_status = status_from_error(error.clone());
                    warn!(%error, status = ?next_status, "failed to start camera capture");
                    if error.is_unsupported_browser() {
                        toast.warning(error.to_string());
                    }
                    session.set(None);
                    status.set(next_status);
                }
            }
        }));
    }

    /// Останавливает активную сессию камеры.
    pub(crate) fn stop(&self) {
        let mut generation = self.generation;
        next_generation(&mut generation);
        let mut pending = self.start_control;
        let control = pending.write().take();
        if let Some(control) = control {
            control.cancel();
        }
        let mut session = self.session;
        let active = session.write().take();
        let mut status = self.status;
        status.set(CameraStatus::Idle);
        if let Some(active) = active {
            let cleanup = active.stop();
            info!("stopping camera capture");
            spawn(async move {
                if let Err(error) = cleanup.await {
                    warn!(%error, "failed to stop camera capture cleanly");
                }
            });
        }
    }

    /// Переключает захват камеры.
    pub(crate) fn toggle(&self, on_frame: CameraFrameCallback) {
        if matches!(self.status(), CameraStatus::Live | CameraStatus::Starting) {
            self.stop();
        } else {
            self.start(on_frame);
        }
    }

    /// Возвращает текущее состояние камеры.
    pub(crate) fn status(&self) -> CameraStatus {
        (self.status)()
    }
}

#[cfg(test)]
mod tests;
