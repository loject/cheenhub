//! Мост событий активной microphone-сессии к состоянию провайдера.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_channel::mpsc;
use futures_util::StreamExt;

use crate::features::microphone::backend::{
    EncodedMicrophoneFrame, MicrophoneError, MicrophoneFrameCallback, MicrophoneLevel,
    MicrophoneStatus,
};
use crate::features::toast::ToastHandle;

const MICROPHONE_LEVEL_UPDATE_INTERVAL_US: u64 = 33_000;

#[derive(Debug, Clone, Copy)]
struct LevelEmissionState {
    timestamp_us: u64,
    active: bool,
}

pub(in crate::features::microphone) fn microphone_callbacks(
    on_frame: MicrophoneFrameCallback,
    runtime: super::MicrophoneRuntime,
    generation: u64,
    uplink: Option<crate::features::microphone::backend::MicrophoneUplinkConfig>,
) -> crate::features::microphone::backend::MicrophoneCallbacks {
    let (events, receiver) = mpsc::unbounded();
    spawn_microphone_callback_relay(receiver, on_frame, runtime, generation);
    let frame_events = events.clone();
    let error_events = events.clone();
    let warning_events = events.clone();
    crate::features::microphone::backend::MicrophoneCallbacks {
        on_frame: Rc::new(move |frame| {
            let _ = frame_events.unbounded_send(MicrophoneCallbackEvent::Frame(frame));
        }),
        on_level: Rc::new(move |next_level| {
            let _ = events.unbounded_send(MicrophoneCallbackEvent::Level(next_level));
        }),
        on_error: Rc::new(move |error| {
            let _ = error_events.unbounded_send(MicrophoneCallbackEvent::Error(error));
        }),
        on_warning: Rc::new(move |message| {
            let _ = warning_events.unbounded_send(MicrophoneCallbackEvent::Warning(message));
        }),
        uplink,
        start_control: Default::default(),
    }
}

fn spawn_microphone_callback_relay(
    mut receiver: mpsc::UnboundedReceiver<MicrophoneCallbackEvent>,
    on_frame: MicrophoneFrameCallback,
    mut runtime: super::MicrophoneRuntime,
    generation: u64,
) {
    spawn(async move {
        let mut level = runtime.level;
        let mut level_active = runtime.level_active;
        let toast = runtime.toast;
        let emission = Rc::new(RefCell::new(None::<LevelEmissionState>));
        while let Some(event) = receiver.next().await {
            if !super::operation_is_current(&runtime, generation) {
                continue;
            }
            match event {
                MicrophoneCallbackEvent::Frame(frame) => {
                    if frame.can_send() {
                        on_frame(frame);
                    }
                }
                MicrophoneCallbackEvent::Level(next_level) => {
                    if should_emit_level(&emission, next_level) {
                        if *level_active.peek() != next_level.active {
                            debug!(
                                source = next_level.source,
                                threshold = next_level.threshold,
                                active = next_level.active,
                                "microphone activation changed"
                            );
                            level_active.set(next_level.active);
                        }
                        level.set(next_level);
                    }
                }
                MicrophoneCallbackEvent::Error(error) => {
                    warn!(%error, "active microphone backend failed");
                    super::next_generation(&mut runtime.generation);
                    super::denoise::cancel(&runtime);
                    let active = runtime.session.peek().clone();
                    super::stop_session_immediately(active.as_ref());
                    super::clear_failed_capture(&runtime, status_from_error(error));
                    if let Some(active) = active {
                        let cleanup = active.stop();
                        spawn(async move {
                            if let Err(error) = cleanup.await {
                                warn!(%error, "failed to clean up failed microphone capture");
                            }
                        });
                    }
                }
                MicrophoneCallbackEvent::Warning(message) => {
                    if !runtime.denoise_runtime.failed() {
                        continue;
                    }
                    warn!(
                        kind = "denoise_failed",
                        "microphone DSP degraded; capture remains active"
                    );
                    if runtime.denoise_runtime.failed() {
                        runtime.denoise_failed.set(true);
                    }
                    apply_warning(message, &toast);
                }
            }
        }
        debug!("microphone callback relay stopped");
    });
}

enum MicrophoneCallbackEvent {
    Frame(EncodedMicrophoneFrame),
    Level(MicrophoneLevel),
    Error(MicrophoneError),
    Warning(&'static str),
}

fn apply_warning(message: &'static str, toast: &ToastHandle) {
    toast.warning(message);
}

fn should_emit_level(
    emission: &Rc<RefCell<Option<LevelEmissionState>>>,
    next_level: MicrophoneLevel,
) -> bool {
    let mut emission = emission.borrow_mut();
    let Some(previous) = *emission else {
        *emission = Some(LevelEmissionState {
            timestamp_us: next_level.timestamp_us,
            active: next_level.active,
        });
        return true;
    };
    let active_changed = previous.active != next_level.active;
    let interval_elapsed = next_level.timestamp_us > previous.timestamp_us
        && next_level
            .timestamp_us
            .saturating_sub(previous.timestamp_us)
            >= MICROPHONE_LEVEL_UPDATE_INTERVAL_US;
    if !active_changed && !interval_elapsed {
        return false;
    }
    *emission = Some(LevelEmissionState {
        timestamp_us: next_level.timestamp_us,
        active: next_level.active,
    });
    true
}

pub(in crate::features::microphone) fn status_from_error(
    error: MicrophoneError,
) -> MicrophoneStatus {
    if error.is_permission_denied() {
        MicrophoneStatus::PermissionDenied
    } else {
        MicrophoneStatus::Error(error.to_string())
    }
}

#[cfg(test)]
mod tests;
