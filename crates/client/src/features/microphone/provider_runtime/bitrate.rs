//! Синхронизация целевого битрейта с текущей или создаваемой сессией микрофона.

use std::rc::Rc;

use dioxus::prelude::*;

use super::super::backend::MicrophoneError;
use super::{
    MicrophoneRuntime, MicrophoneSession, clear_failed_capture, operation_is_current,
    status_from_error,
};

/// Обновляет действующую сессию, если она не заменяется новым захватом.
pub(super) fn update(runtime: MicrophoneRuntime, _bitrate_bps: u32) {
    let Some(session) = runtime.session.peek().clone() else {
        return;
    };
    let generation = *runtime.generation.peek();
    spawn(async move {
        if let Err(error) = synchronize(&runtime, &session, generation).await {
            fail(&runtime, &session, generation, error).await;
        }
    });
}

/// Применяет последнее целевое значение, включая изменения во время асинхронной операции.
pub(super) async fn synchronize(
    runtime: &MicrophoneRuntime,
    session: &Rc<dyn MicrophoneSession>,
    generation: u64,
) -> Result<(), MicrophoneError> {
    while operation_is_current(runtime, generation) {
        let bitrate_bps = *runtime.target_bitrate_bps.peek();
        if let Err(error) = session.set_bitrate_bps(bitrate_bps).await {
            warn!(%error, bitrate_bps, "failed to synchronize microphone bitrate");
            return Err(error);
        }
        if *runtime.target_bitrate_bps.peek() == bitrate_bps {
            debug!(bitrate_bps, "synchronized microphone bitrate");
            return Ok(());
        }
    }
    Ok(())
}

/// Останавливает сессию с неприменённым качеством и не затрагивает новое поколение захвата.
pub(super) async fn fail(
    runtime: &MicrophoneRuntime,
    session: &Rc<dyn MicrophoneSession>,
    generation: u64,
    error: MicrophoneError,
) {
    if operation_is_current(runtime, generation) {
        let mut current = runtime.generation;
        current.set(generation.saturating_add(1));
        session.stop_immediately();
        clear_failed_capture(runtime, status_from_error(error));
    }
    if let Err(error) = session.stop().await {
        warn!(%error, "failed to release microphone after bitrate update failure");
    }
}
