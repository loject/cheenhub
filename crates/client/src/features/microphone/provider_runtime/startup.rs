//! Владелец незавершённого backend-запуска микрофона.
use super::MicrophoneRuntime;
use crate::features::microphone::backend::{
    MicrophoneCallbacks, MicrophoneConfig, MicrophoneError, MicrophoneSession,
};
use dioxus::{core::Runtime, prelude::*};
use std::rc::Rc;

/// Запускает backend в корневом scope, чтобы поздний ресурс можно было освободить после уничтожения UI.
///
/// Возвращает результат текущей попытки; до публикации ресурс принадлежит контроллеру отмены.
pub(super) async fn start(
    runtime: &MicrophoneRuntime,
    config: MicrophoneConfig,
    callbacks: MicrophoneCallbacks,
) -> Result<Rc<dyn MicrophoneSession>, MicrophoneError> {
    let control = callbacks.start_control.clone();
    let mut slot = runtime.start_control;
    slot.set(Some(control.clone()));
    let backend = runtime.backend.clone();
    let (sender, receiver) = futures_channel::oneshot::channel();
    // Browser permission promise нельзя отменить уничтожением Rust future.
    Runtime::current().in_scope(ScopeId::ROOT, || {
        spawn(async move {
            if control.is_cancelled() {
                return;
            }
            let result = backend.start(config, callbacks).await;
            if let Ok(session) = &result {
                let pending = session.clone();
                control.register_cleanup(move || pending.stop_immediately());
            }
            if let Err(Ok(session)) = sender.send(result)
                && let Err(error) = session.stop().await
            {
                warn!(%error, "failed to clean up unobserved microphone session");
            }
        })
    });
    receiver
        .await
        .map_err(|_| MicrophoneError::new("Запуск микрофона отменён."))?
}

/// Отзывает ожидающую попытку и освобождает зарегистрированные ресурсы.
pub(super) fn cancel(runtime: &MicrophoneRuntime) {
    let mut slot = runtime.start_control;
    let control = slot.write().take();
    if let Some(control) = control {
        control.cancel();
        debug!("cancelled pending microphone capture");
    }
}

/// Передаёт владение готовой сессией provider и снимает startup-cleanup.
pub(super) fn publish(runtime: &MicrophoneRuntime) {
    let mut slot = runtime.start_control;
    if let Some(control) = slot.write().take() {
        control.disarm();
    }
}
