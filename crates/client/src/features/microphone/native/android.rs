//! Android-backend микрофона с захватом через `cpal`.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::{info, warn};
use futures_util::FutureExt;

use super::cpal_capture::CpalMicrophoneBackend;
use crate::features::runtime::android::{
    AndroidPermission, ForegroundServiceKind, PermissionResult, android_bridge,
};

use super::super::backend::{
    MicrophoneBackend, MicrophoneCallbacks, MicrophoneConfig, MicrophoneError, MicrophoneSession,
};

/// Android-backend микрофона с системным запросом разрешения.
#[derive(Debug, Default)]
pub(super) struct AndroidMicrophoneBackend;

impl MicrophoneBackend for AndroidMicrophoneBackend {
    fn start(
        &self,
        config: MicrophoneConfig,
        callbacks: MicrophoneCallbacks,
    ) -> futures_util::future::LocalBoxFuture<
        'static,
        Result<Rc<dyn MicrophoneSession>, MicrophoneError>,
    > {
        async move {
            let bridge = android_bridge().map_err(android_error)?;
            let (sender, receiver) = futures_channel::oneshot::channel();
            bridge
                .request_permission(
                    AndroidPermission::RecordAudio,
                    Box::new(move |result| {
                        let _ = sender.send(result);
                    }),
                )
                .map_err(android_error)?;
            match receiver
                .await
                .map_err(|_| {
                    MicrophoneError::new("Android не вернул результат запроса микрофона.")
                })?
                .map_err(android_error)?
            {
                PermissionResult::Granted => {}
                PermissionResult::Denied | PermissionResult::DeniedPermanently => {
                    return Err(MicrophoneError::permission_denied(
                        "Доступ к микрофону запрещён в Android.",
                    ));
                }
            }
            if callbacks.start_control.is_cancelled() {
                return Err(MicrophoneError::new("Запуск микрофона отменён."));
            }
            bridge
                .start_foreground_service(ForegroundServiceKind::Microphone)
                .map_err(android_error)?;
            let foreground = Rc::new(ForegroundCapture(Cell::new(false)));
            let pending = foreground.clone();
            callbacks
                .start_control
                .register_cleanup(move || pending.release());
            let backend = CpalMicrophoneBackend;
            match backend.start(config, callbacks).await {
                Ok(session) => {
                    info!("Android microphone foreground ownership acquired");
                    Ok(Rc::new(AndroidMicrophoneSession {
                        inner: session,
                        foreground,
                        stopped: Cell::new(false),
                    }) as Rc<dyn MicrophoneSession>)
                }
                Err(error) => {
                    foreground.release();
                    Err(error)
                }
            }
        }
        .boxed_local()
    }
}

// Один владелец счётчика foreground service на попытку запуска и её сессию.
struct ForegroundCapture(Cell<bool>);

impl ForegroundCapture {
    fn release(&self) {
        if self.0.replace(true) {
            return;
        }
        match android_bridge().map_err(android_error).and_then(|bridge| {
            bridge
                .stop_foreground_service(ForegroundServiceKind::Microphone)
                .map_err(android_error)
        }) {
            Ok(()) => info!("Android microphone foreground ownership released immediately"),
            Err(error) => {
                warn!(%error, "failed to release Android microphone foreground ownership")
            }
        }
    }
}

impl Drop for ForegroundCapture {
    fn drop(&mut self) {
        self.release();
    }
}

struct AndroidMicrophoneSession {
    inner: Rc<dyn MicrophoneSession>,
    foreground: Rc<ForegroundCapture>,
    stopped: Cell<bool>,
}

impl MicrophoneSession for AndroidMicrophoneSession {
    fn stop_immediately(&self) {
        if self.stopped.replace(true) {
            return;
        }
        self.inner.stop_immediately();
        self.foreground.release();
    }

    fn stop(&self) -> futures_util::future::LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        self.stop_immediately();
        let inner = self.inner.clone();
        async move {
            let capture_result = inner.stop().await;
            capture_result?;
            Ok(())
        }
        .boxed_local()
    }

    fn set_bitrate_bps(
        &self,
        bitrate_bps: u32,
    ) -> futures_util::future::LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        self.inner.set_bitrate_bps(bitrate_bps)
    }

    fn set_input_gain(&self, input_gain: f32) -> Result<(), MicrophoneError> {
        self.inner.set_input_gain(input_gain)
    }
}

impl Drop for AndroidMicrophoneSession {
    fn drop(&mut self) {
        self.stop_immediately();
    }
}

fn android_error(error: impl std::fmt::Display) -> MicrophoneError {
    MicrophoneError::new(format!("Android audio bridge вернул ошибку: {error}"))
}
