//! Microphone provider runtime helpers.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_channel::mpsc;
use futures_util::StreamExt;

use super::backend::{
    MicrophoneBackend, MicrophoneConfig, MicrophoneFrameCallback, MicrophoneLevel,
    MicrophoneSession, MicrophoneStatus, MicrophoneUplinkConfig,
};
use super::provider::{ActiveCapture, MicrophoneCommand};
use crate::features::toast::ToastHandle;

mod bitrate;
mod denoise;
mod device_persistence;
mod events;
mod startup;
pub(super) use device_persistence::persist_input_device;
#[cfg(test)]
mod tests;
pub(super) use events::{microphone_callbacks, status_from_error};

#[derive(Clone)]
pub(super) struct MicrophoneRuntime {
    pub(super) backend: Rc<dyn MicrophoneBackend>,
    pub(super) status: Signal<MicrophoneStatus>,
    pub(super) level: Signal<MicrophoneLevel>,
    pub(super) level_active: Signal<bool>,
    pub(super) session: Signal<Option<Rc<dyn MicrophoneSession>>>,
    pub(super) generation: Signal<u64>,
    pub(super) start_control: Signal<Option<super::backend::MicrophoneStartControl>>,
    pub(super) selected_input_device_id: Signal<Option<String>>,
    pub(super) input_volume_percent: Signal<u32>,
    /// Сохраняемая клавиша глобальной активации микрофона.
    /// Поколение записи привязки; нечётное значение закрывает передачу на время назначения.
    pub(super) recording_generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub(super) push_to_talk_key: Signal<super::push_to_talk::PushToTalkKey>,
    pub(super) activation_mode: Signal<super::backend::MicrophoneActivationMode>,
    pub(super) activation_runtime:
        std::sync::Arc<std::sync::Mutex<super::backend::ActivationConfig>>,
    pub(super) vad_threshold_percent: Signal<u32>,
    /// Независимый сохраняемый порог вероятности речи RNNoise.
    pub(super) neural_vad_threshold_percent: Signal<u32>,
    pub(super) denoise_mode: Signal<super::denoise::DenoiseMode>,
    pub(super) denoise_pending: Signal<bool>,
    /// Реактивный статус отказа текущего DSP, отдельный от сохраняемого выбора.
    pub(super) denoise_failed: Signal<bool>,
    /// Таймер операции denoise; управляемое время позволяет проверять отмену без внешнего runtime.
    pub(super) denoise_timeout: fn() -> futures_util::future::LocalBoxFuture<'static, ()>,
    /// Отмена ожидающего изменения при смене поколения сессии.
    pub(super) denoise_cancel: Rc<std::cell::RefCell<Option<futures_channel::oneshot::Sender<()>>>>,
    pub(super) denoise_runtime: std::sync::Arc<super::denoise::RuntimeSwitch>,
    pub(super) active_capture: Signal<ActiveCapture>,
    pub(super) active_on_frame: Signal<Option<MicrophoneFrameCallback>>,
    pub(super) active_uplink: Signal<Option<MicrophoneUplinkConfig>>,
    pub(super) target_bitrate_bps: Signal<u32>,
    pub(super) toast: ToastHandle,
}

pub(super) async fn run_microphone_runtime(
    mut receiver: mpsc::UnboundedReceiver<MicrophoneCommand>,
    runtime: MicrophoneRuntime,
) {
    info!("microphone provider runtime started");
    while let Some(command) = receiver.next().await {
        match command {
            MicrophoneCommand::Start {
                operation_generation,
                on_frame,
                capture,
                uplink,
            } => {
                if operation_is_current(&runtime, operation_generation) {
                    denoise::cancel(&runtime);
                    start_capture(
                        runtime.clone(),
                        operation_generation,
                        on_frame,
                        capture,
                        uplink,
                    );
                }
            }
            MicrophoneCommand::Restart {
                operation_generation,
                on_frame,
                capture,
                uplink,
            } => {
                if operation_is_current(&runtime, operation_generation) {
                    denoise::cancel(&runtime);
                    restart_capture(
                        runtime.clone(),
                        operation_generation,
                        on_frame,
                        capture,
                        uplink,
                    );
                }
            }
            MicrophoneCommand::Stop {
                operation_generation,
            } => {
                if operation_is_current(&runtime, operation_generation) {
                    denoise::cancel(&runtime);
                    stop_capture(runtime.clone());
                }
            }
            MicrophoneCommand::SetActivation { config } => {
                let session = runtime.session.peek().clone();
                if let Some(session) = session
                    && let Err(error) = session.set_activation_config(config)
                {
                    warn!(%error, "failed to update live microphone activation");
                }
            }
            MicrophoneCommand::SetDenoise {
                mode,
                operation_generation,
            } => {
                if operation_is_current(&runtime, operation_generation) {
                    denoise::apply(runtime.clone(), mode);
                }
            }
            MicrophoneCommand::SetBitrate { bitrate_bps } => {
                bitrate::update(runtime.clone(), bitrate_bps);
            }
            MicrophoneCommand::SetInputGain { input_gain } => {
                update_input_gain(runtime.clone(), input_gain);
            }
        }
    }
    debug!("microphone provider runtime command channel closed");
}

fn start_capture(
    runtime: MicrophoneRuntime,
    operation_generation: u64,
    on_frame: MicrophoneFrameCallback,
    capture: ActiveCapture,
    uplink: Option<MicrophoneUplinkConfig>,
) {
    let previous_status = runtime.status.peek().clone();
    info!(
        ?previous_status,
        ?capture,
        has_uplink = uplink.is_some(),
        "starting microphone capture"
    );
    prepare_capture_state(&runtime, on_frame.clone(), capture, uplink.clone());
    runtime.denoise_runtime.store(
        *runtime.denoise_mode.peek() == super::denoise::DenoiseMode::Rnnoise,
        std::sync::atomic::Ordering::Relaxed,
    );
    let mut failed = runtime.denoise_failed;
    failed.set(false);
    let config = capture_config(&runtime);

    spawn(async move {
        if !operation_is_current(&runtime, operation_generation) {
            return;
        }
        let callbacks = microphone_callbacks(
            on_frame.clone(),
            runtime.clone(),
            operation_generation,
            uplink.clone(),
        );
        match startup::start(&runtime, config, callbacks).await {
            Ok(next_session) => {
                if !operation_is_current(&runtime, operation_generation) {
                    next_session.stop_immediately();
                    if let Err(error) = next_session.stop().await {
                        warn!(%error, "failed to stop stale microphone capture after start");
                    }
                    return;
                }
                let activation = *runtime
                    .activation_runtime
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if let Err(error) = next_session.set_activation_config(activation) {
                    warn!(%error, "failed to apply current microphone activation after start");
                }
                let input_gain = gain_from_percent(*runtime.input_volume_percent.peek());
                if let Err(error) = next_session.set_input_gain(input_gain) {
                    next_session.stop_immediately();
                    if let Err(stop_error) = next_session.stop().await {
                        warn!(%stop_error, "failed to stop microphone after input gain update failure");
                    }
                    let next_status = status_from_error(error.clone());
                    warn!(%error, input_gain, "failed to apply current microphone input gain after start");
                    if operation_is_current(&runtime, operation_generation) {
                        clear_failed_capture(&runtime, next_status);
                    }
                    return;
                }
                if let Err(error) =
                    bitrate::synchronize(&runtime, &next_session, operation_generation).await
                {
                    bitrate::fail(&runtime, &next_session, operation_generation, error).await;
                    return;
                }
                if !operation_is_current(&runtime, operation_generation) {
                    next_session.stop_immediately();
                    if let Err(error) = next_session.stop().await {
                        warn!(%error, "failed to stop stale microphone after configuration update");
                    }
                    return;
                }
                let mut session = runtime.session;
                let mut status = runtime.status;
                let mut active_capture = runtime.active_capture;
                let mut active_on_frame = runtime.active_on_frame;
                let mut active_uplink = runtime.active_uplink;
                startup::publish(&runtime);
                session.set(Some(next_session));
                status.set(MicrophoneStatus::Live);
                active_capture.set(capture);
                active_on_frame.set(Some(on_frame));
                active_uplink.set(uplink);
            }
            Err(error) => {
                if !operation_is_current(&runtime, operation_generation) {
                    return;
                }
                startup::cancel(&runtime);
                let next_status = status_from_error(error.clone());
                warn!(%error, status = ?next_status, "failed to start microphone capture");
                clear_failed_capture(&runtime, next_status);
            }
        }
    });
}

fn restart_capture(
    runtime: MicrophoneRuntime,
    operation_generation: u64,
    on_frame: MicrophoneFrameCallback,
    capture: ActiveCapture,
    uplink: Option<MicrophoneUplinkConfig>,
) {
    let previous_session = runtime.session.peek().clone();
    stop_session_immediately(previous_session.as_ref());
    prepare_capture_state(&runtime, on_frame.clone(), capture, uplink.clone());
    runtime.denoise_runtime.store(
        *runtime.denoise_mode.peek() == super::denoise::DenoiseMode::Rnnoise,
        std::sync::atomic::Ordering::Relaxed,
    );
    let mut failed = runtime.denoise_failed;
    failed.set(false);
    let config = capture_config(&runtime);

    spawn(async move {
        if let Some(previous_session) = previous_session
            && let Err(error) = previous_session.stop().await
        {
            warn!(%error, "failed to stop previous microphone capture before restart");
        }
        if !operation_is_current(&runtime, operation_generation) {
            return;
        }

        let callbacks = microphone_callbacks(
            on_frame.clone(),
            runtime.clone(),
            operation_generation,
            uplink.clone(),
        );
        match startup::start(&runtime, config, callbacks).await {
            Ok(next_session) => {
                if !operation_is_current(&runtime, operation_generation) {
                    next_session.stop_immediately();
                    if let Err(error) = next_session.stop().await {
                        warn!(%error, "failed to stop stale microphone capture after restart");
                    }
                    return;
                }
                let activation = *runtime
                    .activation_runtime
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if let Err(error) = next_session.set_activation_config(activation) {
                    warn!(%error, "failed to apply current microphone activation after start");
                }
                let input_gain = gain_from_percent(*runtime.input_volume_percent.peek());
                if let Err(error) = next_session.set_input_gain(input_gain) {
                    next_session.stop_immediately();
                    if let Err(stop_error) = next_session.stop().await {
                        warn!(%stop_error, "failed to stop microphone after input gain update failure");
                    }
                    let next_status = status_from_error(error.clone());
                    warn!(%error, input_gain, "failed to apply current microphone input gain after restart");
                    if operation_is_current(&runtime, operation_generation) {
                        clear_failed_capture(&runtime, next_status);
                    }
                    return;
                }
                if let Err(error) =
                    bitrate::synchronize(&runtime, &next_session, operation_generation).await
                {
                    bitrate::fail(&runtime, &next_session, operation_generation, error).await;
                    return;
                }
                if !operation_is_current(&runtime, operation_generation) {
                    next_session.stop_immediately();
                    if let Err(error) = next_session.stop().await {
                        warn!(%error, "failed to stop stale microphone after configuration update");
                    }
                    return;
                }
                let mut session = runtime.session;
                let mut status = runtime.status;
                let mut active_capture = runtime.active_capture;
                let mut active_on_frame = runtime.active_on_frame;
                let mut active_uplink = runtime.active_uplink;
                startup::publish(&runtime);
                session.set(Some(next_session));
                status.set(MicrophoneStatus::Live);
                active_capture.set(capture);
                active_on_frame.set(Some(on_frame));
                active_uplink.set(uplink);
            }
            Err(error) => {
                if !operation_is_current(&runtime, operation_generation) {
                    return;
                }
                startup::cancel(&runtime);
                let next_status = status_from_error(error.clone());
                warn!(%error, status = ?next_status, "failed to restart microphone capture");
                clear_failed_capture(&runtime, next_status);
            }
        }
    });
}

fn stop_capture(runtime: MicrophoneRuntime) {
    startup::cancel(&runtime);
    let active_session = runtime.session.peek().clone();
    stop_session_immediately(active_session.as_ref());
    let mut session = runtime.session;
    let mut status = runtime.status;
    let mut level = runtime.level;
    let mut level_active = runtime.level_active;
    let mut active_capture = runtime.active_capture;
    let mut active_on_frame = runtime.active_on_frame;
    let mut active_uplink = runtime.active_uplink;
    session.set(None);
    reset_level(&mut level, &mut level_active);
    status.set(MicrophoneStatus::Idle);
    active_capture.set(ActiveCapture::None);
    active_on_frame.set(None);
    active_uplink.set(None);

    let Some(active_session) = active_session else {
        return;
    };
    spawn(async move {
        if let Err(error) = active_session.stop().await {
            warn!(%error, "failed to stop microphone capture cleanly");
        }
    });
}

fn update_input_gain(runtime: MicrophoneRuntime, input_gain: f32) {
    let Some(active_session) = runtime.session.peek().clone() else {
        return;
    };
    if let Err(error) = active_session.set_input_gain(input_gain) {
        warn!(%error, input_gain, "failed to update microphone input gain");
    }
}

fn prepare_capture_state(
    runtime: &MicrophoneRuntime,
    on_frame: MicrophoneFrameCallback,
    capture: ActiveCapture,
    uplink: Option<MicrophoneUplinkConfig>,
) {
    let mut status = runtime.status;
    let mut level = runtime.level;
    let mut level_active = runtime.level_active;
    let mut active_capture = runtime.active_capture;
    let mut active_on_frame = runtime.active_on_frame;
    let mut active_uplink = runtime.active_uplink;
    status.set(MicrophoneStatus::Starting);
    active_capture.set(capture);
    active_on_frame.set(Some(on_frame));
    active_uplink.set(uplink);
    reset_level(&mut level, &mut level_active);
}

fn clear_failed_capture(runtime: &MicrophoneRuntime, next_status: MicrophoneStatus) {
    startup::cancel(runtime);
    let mut session = runtime.session;
    let mut level = runtime.level;
    let mut level_active = runtime.level_active;
    let mut status = runtime.status;
    let mut active_capture = runtime.active_capture;
    let mut active_on_frame = runtime.active_on_frame;
    let mut active_uplink = runtime.active_uplink;
    session.set(None);
    reset_level(&mut level, &mut level_active);
    status.set(next_status);
    active_capture.set(ActiveCapture::None);
    active_on_frame.set(None);
    active_uplink.set(None);
}

fn capture_config(runtime: &MicrophoneRuntime) -> MicrophoneConfig {
    MicrophoneConfig {
        device_id: runtime.selected_input_device_id.peek().clone(),
        input_gain: gain_from_percent(*runtime.input_volume_percent.peek()),
        denoise_enabled: *runtime.denoise_mode.peek() == super::denoise::DenoiseMode::Rnnoise,
        denoise_enabled_live: Some(runtime.denoise_runtime.clone()),
        browser_denoise_enabled: *runtime.denoise_mode.peek()
            == super::denoise::DenoiseMode::Browser,
        activation_mode: *runtime.activation_mode.peek(),
        activation_live: Some(runtime.activation_runtime.clone()),
        push_to_talk_key: *runtime.push_to_talk_key.peek(),
        recording_generation: runtime.recording_generation.clone(),
        vad_threshold: threshold_from_percent(*runtime.vad_threshold_percent.peek()),
        neural_vad_threshold: *runtime.neural_vad_threshold_percent.peek() as f32 / 100.0,
        bitrate_bps: *runtime.target_bitrate_bps.peek(),
        ..MicrophoneConfig::default()
    }
}

fn operation_is_current(runtime: &MicrophoneRuntime, expected: u64) -> bool {
    let current = *runtime.generation.peek();
    if current == expected {
        return true;
    }
    debug!(
        expected,
        current, "discarded stale microphone runtime command"
    );
    false
}

pub(super) fn stop_session_immediately(session: Option<&Rc<dyn MicrophoneSession>>) {
    if let Some(session) = session {
        session.stop_immediately();
    }
}

pub(super) fn next_generation(generation: &mut Signal<u64>) -> u64 {
    let next_generation = generation.peek().saturating_add(1);
    generation.set(next_generation);
    next_generation
}

pub(super) fn reset_level(level: &mut Signal<MicrophoneLevel>, level_active: &mut Signal<bool>) {
    if *level_active.peek() {
        level_active.set(false);
    }
    level.set(default_level());
}

pub(super) fn default_level() -> MicrophoneLevel {
    MicrophoneLevel {
        rms: 0.0,
        active: false,
        source: "RMS",
        threshold: MicrophoneConfig::default().vad_threshold,
        timestamp_us: 0,
    }
}

pub(super) fn gain_from_percent(volume_percent: u32) -> f32 {
    volume_percent.min(200) as f32 / 100.0
}

pub(super) fn threshold_from_percent(threshold_percent: u32) -> f32 {
    threshold_percent.min(100) as f32 / 1000.0
}

/// Ограничивает ожидание смены денойзера через платформенный async runtime.
pub(super) fn denoise_timeout() -> futures_util::future::LocalBoxFuture<'static, ()> {
    Box::pin(crate::features::runtime::sleep_ms(3_000))
}
