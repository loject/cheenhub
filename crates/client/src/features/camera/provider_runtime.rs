//! Вспомогательные функции runtime-провайдера камеры.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_channel::mpsc;
use futures_util::StreamExt;

use super::backend::{
    CameraCallbacks, CameraError, CameraFrameCallback, CameraSession, CameraStatus,
    EncodedCameraFrame,
};

pub(super) fn camera_callbacks(
    on_frame: CameraFrameCallback,
    session: Signal<Option<Rc<dyn CameraSession>>>,
    status: Signal<CameraStatus>,
    generation: Signal<u64>,
    start_generation: u64,
    pending: Signal<Option<super::backend::CameraStartControl>>,
    start_control: super::backend::CameraStartControl,
) -> CameraCallbacks {
    let (events, receiver) = mpsc::unbounded();
    spawn_camera_callback_relay(
        receiver,
        on_frame,
        session,
        status,
        generation,
        start_generation,
        pending,
    );

    let ended_events = events.clone();
    let error_events = events.clone();
    CameraCallbacks {
        start_control,
        on_frame: Rc::new(move |frame| {
            let _ = events.unbounded_send(CameraCallbackEvent::Frame(frame));
        }),
        on_ended: Rc::new(move || {
            let _ = ended_events.unbounded_send(CameraCallbackEvent::Ended);
        }),
        on_error: Rc::new(move |error| {
            let _ = error_events.unbounded_send(CameraCallbackEvent::Error(error));
        }),
    }
}

fn spawn_camera_callback_relay(
    mut receiver: mpsc::UnboundedReceiver<CameraCallbackEvent>,
    on_frame: CameraFrameCallback,
    mut session: Signal<Option<Rc<dyn CameraSession>>>,
    mut status: Signal<CameraStatus>,
    mut generation: Signal<u64>,
    start_generation: u64,
    mut pending: Signal<Option<super::backend::CameraStartControl>>,
) {
    spawn(async move {
        while let Some(event) = receiver.next().await {
            if *generation.peek() != start_generation {
                debug!("ignored stale camera callback");
                continue;
            }
            match event {
                CameraCallbackEvent::Frame(frame) => on_frame(frame),
                CameraCallbackEvent::Error(error) => {
                    next_generation(&mut generation);
                    let control = pending.write().take();
                    if let Some(control) = control {
                        control.cancel();
                    }
                    let active = session.write().take();
                    if let Some(active) = active {
                        let cleanup = active.stop();
                        spawn(async move {
                            if let Err(error) = cleanup.await {
                                warn!(%error, "failed to clean up ended camera capture");
                            }
                        });
                    }
                    warn!(%error, "camera capture failed");
                    status.set(status_from_error(error));
                }
                CameraCallbackEvent::Ended => {
                    let ended_generation_value = next_generation(&mut generation);
                    let control = pending.write().take();
                    if let Some(control) = control {
                        control.cancel();
                    }
                    let active = session.write().take();
                    if let Some(active) = active {
                        let cleanup = active.stop();
                        spawn(async move {
                            if let Err(error) = cleanup.await {
                                warn!(%error, "failed to clean up ended camera capture");
                            }
                        });
                    }
                    status.set(CameraStatus::Idle);
                    info!(
                        generation = ended_generation_value,
                        "camera capture ended by browser"
                    );
                }
            }
        }
        debug!("camera callback relay stopped");
    });
}

enum CameraCallbackEvent {
    Frame(EncodedCameraFrame),
    Ended,
    Error(CameraError),
}

pub(super) fn status_from_error(error: CameraError) -> CameraStatus {
    if error.is_permission_denied() {
        CameraStatus::PermissionDenied
    } else {
        CameraStatus::Error(error.to_string())
    }
}

pub(super) fn next_generation(generation: &mut Signal<u64>) -> u64 {
    let next_generation = generation.peek().saturating_add(1);
    generation.set(next_generation);
    next_generation
}
