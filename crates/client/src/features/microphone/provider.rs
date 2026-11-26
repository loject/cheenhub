//! Microphone context provider.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_channel::mpsc;

use super::backend::{
    MicrophoneActivationMode, MicrophoneFrameCallback, MicrophoneLevel, MicrophoneStatus,
    MicrophoneUplinkConfig,
};
use super::provider_runtime::next_generation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ActiveCapture {
    None,
    Preview,
    Voice,
}

pub(super) enum MicrophoneCommand {
    Start {
        operation_generation: u64,
        on_frame: MicrophoneFrameCallback,
        capture: ActiveCapture,
        uplink: Option<MicrophoneUplinkConfig>,
    },
    Restart {
        operation_generation: u64,
        on_frame: MicrophoneFrameCallback,
        capture: ActiveCapture,
        uplink: Option<MicrophoneUplinkConfig>,
    },
    Stop {
        operation_generation: u64,
    },
    SetActivation {
        config: super::backend::ActivationConfig,
    },
    SetDenoise {
        operation_generation: u64,
        mode: super::denoise::DenoiseMode,
    },
    SetBitrate {
        bitrate_bps: u32,
    },
    SetInputGain {
        input_gain: f32,
    },
}

/// Context handle used by features that need microphone input.
#[derive(Clone)]
pub(crate) struct MicrophoneHandle {
    /// Сохраняемый явный выбор микрофона; stop и ошибки захвата его не меняют.
    pub(super) voice_enabled: Signal<bool>,
    pub(super) status: Signal<MicrophoneStatus>,
    pub(super) level: Signal<MicrophoneLevel>,
    pub(super) level_active: Signal<bool>,
    pub(super) generation: Signal<u64>,
    pub(super) session: Signal<Option<Rc<dyn super::backend::MicrophoneSession>>>,
    pub(super) start_control: Signal<Option<super::backend::MicrophoneStartControl>>,
    pub(super) commands: mpsc::UnboundedSender<MicrophoneCommand>,
    pub(super) selected_input_device_id: Signal<Option<String>>,
    pub(super) selected_input_device_label: Signal<Option<String>>,
    pub(super) input_volume_percent: Signal<u32>,
    /// Сохраняемая клавиша глобальной активации микрофона.
    /// Поколение записи привязки; нечётное значение закрывает передачу на время назначения.
    pub(super) recording_generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub(super) push_to_talk_key: Signal<super::push_to_talk::PushToTalkKey>,
    /// Состояние Linux portal и подтверждённая привязка для реактивного интерфейса.
    pub(super) push_to_talk_update: Signal<Option<super::push_to_talk::Update>>,
    pub(super) activation_mode: Signal<MicrophoneActivationMode>,
    pub(super) activation_runtime:
        std::sync::Arc<std::sync::Mutex<super::backend::ActivationConfig>>,
    pub(super) vad_threshold_percent: Signal<u32>,
    /// Независимый сохраняемый порог вероятности речи RNNoise.
    pub(super) neural_vad_threshold_percent: Signal<u32>,
    pub(super) denoise_mode: Signal<super::denoise::DenoiseMode>,
    pub(super) denoise_pending: Signal<bool>,
    /// Реактивный статус отказа текущего DSP, отдельный от сохраняемого выбора.
    pub(super) denoise_failed: Signal<bool>,
    pub(super) denoise_runtime: std::sync::Arc<super::denoise::RuntimeSwitch>,
    pub(super) active_capture: Signal<ActiveCapture>,
    /// Last on_frame callback used to start/restart capture.
    /// Kept so that device changes during an active session can trigger a restart.
    pub(super) active_on_frame: Signal<Option<MicrophoneFrameCallback>>,
    /// Последняя uplink-конфигурация для restart активной сессии.
    pub(super) active_uplink: Signal<Option<MicrophoneUplinkConfig>>,
    /// Целевой битрейт кодировщика; применяется при старте и live-сессии.
    pub(super) target_bitrate_bps: Signal<u32>,
}

impl MicrophoneHandle {
    /// Starts microphone capture with the default configuration.
    #[allow(dead_code)]
    pub(crate) fn start(&self, on_frame: MicrophoneFrameCallback) {
        let active_capture = *self.active_capture.peek();
        match active_capture {
            ActiveCapture::Preview => {
                self.restart_capture(on_frame, ActiveCapture::Voice, None);
            }
            ActiveCapture::Voice
                if matches!(
                    self.status_untracked(),
                    MicrophoneStatus::Starting | MicrophoneStatus::Live
                ) => {}
            ActiveCapture::Voice => {
                self.restart_capture(on_frame, ActiveCapture::Voice, None);
            }
            _ => {
                self.start_capture(on_frame, ActiveCapture::Voice, None);
            }
        }
    }

    /// Запускает voice capture с отдельным low-latency uplink.
    #[allow(dead_code)]
    pub(crate) fn start_with_uplink(
        &self,
        on_frame: MicrophoneFrameCallback,
        uplink: MicrophoneUplinkConfig,
    ) {
        match *self.active_capture.peek() {
            ActiveCapture::Preview => {
                self.restart_capture(on_frame, ActiveCapture::Voice, Some(uplink));
            }
            ActiveCapture::Voice
                if matches!(
                    self.status_untracked(),
                    MicrophoneStatus::Starting | MicrophoneStatus::Live
                ) => {}
            ActiveCapture::Voice => {
                self.restart_capture(on_frame, ActiveCapture::Voice, Some(uplink));
            }
            _ => self.start_capture(on_frame, ActiveCapture::Voice, Some(uplink)),
        }
    }

    /// Starts microphone capture for settings level preview when no voice capture is active.
    pub(crate) fn start_level_preview(&self) {
        let active_capture = *self.active_capture.peek();
        let status = self.status_untracked();
        if !should_start_level_preview(&status, active_capture) {
            debug!(
                ?status,
                ?active_capture,
                "skipping microphone level preview capture start"
            );
            return;
        }

        info!(
            previous_status = ?status,
            ?active_capture,
            "starting microphone level preview capture"
        );
        self.start_capture(Rc::new(|_| {}), ActiveCapture::Preview, None);
    }

    /// Stops microphone capture only when it is owned by the settings level preview.
    pub(crate) fn stop_level_preview(&self) {
        let active_capture = *self.active_capture.peek();
        if !should_stop_level_preview(active_capture) {
            return;
        }

        info!("stopping microphone level preview capture");
        self.stop();
    }

    fn start_capture(
        &self,
        on_frame: MicrophoneFrameCallback,
        capture: ActiveCapture,
        uplink: Option<MicrophoneUplinkConfig>,
    ) {
        if capture == ActiveCapture::Voice && !*self.voice_enabled.peek() {
            debug!("skipping voice capture start for muted microphone preference");
            return;
        }
        // Lifecycle-команды могут продолжаться после `await` вне реактивного scope Dioxus.
        // Здесь нужна только моментальная проверка, а не подписка текущей задачи на Signal.
        let previous_status = self.status_untracked();
        if matches!(
            previous_status,
            MicrophoneStatus::Starting | MicrophoneStatus::Live
        ) {
            debug!(
                ?previous_status,
                ?capture,
                "skipping duplicate microphone capture start"
            );
            return;
        }

        self.cancel_pending_start();
        let mut generation = self.generation;
        let operation_generation = next_generation(&mut generation);
        let mut owner = self.active_capture;
        owner.set(capture);
        self.send_command(MicrophoneCommand::Start {
            operation_generation,
            on_frame,
            capture,
            uplink,
        });
    }

    /// Restarts microphone capture with a fresh frame callback.
    #[allow(dead_code)]
    pub(crate) fn restart(&self, on_frame: MicrophoneFrameCallback) {
        self.restart_capture(on_frame, ActiveCapture::Voice, None);
    }

    /// Перезапускает voice capture с отдельным low-latency uplink.
    #[allow(dead_code)]
    pub(crate) fn restart_with_uplink(
        &self,
        on_frame: MicrophoneFrameCallback,
        uplink: MicrophoneUplinkConfig,
    ) {
        self.restart_capture(on_frame, ActiveCapture::Voice, Some(uplink));
    }

    pub(super) fn restart_capture(
        &self,
        on_frame: MicrophoneFrameCallback,
        capture: ActiveCapture,
        uplink: Option<MicrophoneUplinkConfig>,
    ) {
        if capture == ActiveCapture::Voice && !*self.voice_enabled.peek() {
            debug!("skipping voice capture restart for muted microphone preference");
            return;
        }
        self.cancel_pending_start();
        let mut generation = self.generation;
        let operation_generation = next_generation(&mut generation);
        let mut owner = self.active_capture;
        owner.set(capture);
        self.send_command(MicrophoneCommand::Restart {
            operation_generation,
            on_frame,
            capture,
            uplink,
        });
    }

    /// Stops the active microphone session.
    pub(crate) fn stop(&self) {
        self.cancel_pending_start();
        let mut generation = self.generation;
        let operation_generation = next_generation(&mut generation);
        let active = self.session.peek().clone();
        super::provider_runtime::stop_session_immediately(active.as_ref());
        let mut session = self.session;
        session.set(None);
        let mut status = self.status;
        status.set(MicrophoneStatus::Idle);
        let mut level = self.level;
        let mut level_active = self.level_active;
        super::provider_runtime::reset_level(&mut level, &mut level_active);
        if let Some(active) = active {
            let cleanup = active.stop();
            spawn(async move {
                if let Err(error) = cleanup.await {
                    warn!(%error, "failed to finish microphone cleanup");
                }
            });
        }
        let mut owner = self.active_capture;
        owner.set(ActiveCapture::None);
        let mut on_frame = self.active_on_frame;
        on_frame.set(None);
        let mut uplink = self.active_uplink;
        uplink.set(None);
        self.send_command(MicrophoneCommand::Stop {
            operation_generation,
        });
    }

    /// Отзывает голосовой захват, сохраняя независимый preview настроек.
    pub(crate) fn stop_voice_capture(&self) {
        if *self.active_capture.peek() != ActiveCapture::Preview {
            self.stop();
        }
    }

    fn cancel_pending_start(&self) {
        let mut slot = self.start_control;
        let control = slot.write().take();
        if let Some(control) = control {
            control.cancel();
        }
    }

    /// Toggles microphone capture.
    #[allow(dead_code)]
    pub(crate) fn toggle(&self, on_frame: MicrophoneFrameCallback) {
        let active_capture = *self.active_capture.peek();
        match active_capture {
            ActiveCapture::Preview => {
                self.restart_capture(on_frame, ActiveCapture::Voice, None);
            }
            ActiveCapture::Voice
                if matches!(
                    self.status_untracked(),
                    MicrophoneStatus::Live | MicrophoneStatus::Starting
                ) =>
            {
                self.stop();
            }
            _ => {
                self.start(on_frame);
            }
        }
    }

    /// Returns the current microphone status.
    pub(crate) fn status(&self) -> MicrophoneStatus {
        (self.status)()
    }

    /// Возвращает выбранный алгоритм подавления фонового шума.
    pub(crate) fn denoise_mode(&self) -> super::denoise::DenoiseMode {
        (self.denoise_mode)()
    }

    /// Указывает отказ RNNoise в текущей сессии; сохраняемый выбор остаётся доступен для retry.
    pub(crate) fn denoise_failed(&self) -> bool {
        (self.denoise_failed)()
    }

    /// Указывает фактическое использование neural VAD, исключая отказ DSP.
    pub(crate) fn neural_vad_active(&self) -> bool {
        self.denoise_mode() == super::denoise::DenoiseMode::Rnnoise && !self.denoise_failed()
    }

    /// Указывает, ожидается ли применение текущего режима в активной сессии.
    pub(crate) fn denoise_pending(&self) -> bool {
        (self.denoise_pending)()
    }

    /// Обновляет настройку подавления шума без перезапуска capture-сессии.
    pub(crate) fn set_denoise_mode(&self, mode: super::denoise::DenoiseMode) {
        let mode = super::denoise::supported_mode(mode);
        if *self.denoise_pending.peek()
            || (*self.denoise_mode.peek() == mode
                && !*self.denoise_failed.peek()
                && !self.denoise_runtime.failed())
        {
            return;
        }
        let mut pending = self.denoise_pending;
        pending.set(true);
        self.send_command(MicrophoneCommand::SetDenoise {
            mode,
            operation_generation: *self.generation.peek(),
        });
    }

    /// Returns the current microphone status without creating a reactive subscription.
    pub(crate) fn status_untracked(&self) -> MicrophoneStatus {
        self.status.peek().clone()
    }

    /// Возвращает поколение текущей операции для отмены устаревшей внешней подготовки.
    #[allow(dead_code)]
    pub(crate) fn operation_generation(&self) -> u64 {
        *self.generation.peek()
    }

    /// Returns the latest measured microphone input level.
    #[allow(dead_code)]
    pub(crate) fn level(&self) -> MicrophoneLevel {
        (self.level)()
    }

    /// Возвращает, открыт ли gate голосовой активности микрофона.
    pub(crate) fn level_active(&self) -> bool {
        (self.level_active)()
    }

    /// Updates the target encoder bitrate for current and future sessions.
    pub(crate) fn set_bitrate_bps(&self, bitrate_bps: u32) {
        let mut target_bitrate = self.target_bitrate_bps;
        if *target_bitrate.peek() == bitrate_bps {
            return;
        }
        target_bitrate.set(bitrate_bps);
        self.send_command(MicrophoneCommand::SetBitrate { bitrate_bps });
    }

    /// Применяет gain к текущей сессии без повторного запуска capture/uplink.
    pub(super) fn set_input_gain(&self, input_gain: f32) {
        self.send_command(MicrophoneCommand::SetInputGain { input_gain });
    }

    fn send_command(&self, command: MicrophoneCommand) {
        if self.commands.unbounded_send(command).is_err() {
            warn!("microphone runtime command receiver is unavailable");
        }
    }
}

fn should_start_level_preview(status: &MicrophoneStatus, active_capture: ActiveCapture) -> bool {
    active_capture == ActiveCapture::None
        && matches!(
            status,
            MicrophoneStatus::Idle
                | MicrophoneStatus::PermissionDenied
                | MicrophoneStatus::Error(_)
        )
}

fn should_stop_level_preview(active_capture: ActiveCapture) -> bool {
    active_capture == ActiveCapture::Preview
}

#[cfg(test)]
impl MicrophoneHandle {
    /// Возвращает текущий целевой битрейт для unit-тестов других фич.
    pub(crate) fn target_bitrate_bps_for_test(&self) -> u32 {
        *self.target_bitrate_bps.peek()
    }

    /// Создаёт handle с нейтральным состоянием для unit-тестов других фич.
    pub(crate) fn for_test() -> Self {
        let (commands, _commands_rx) = mpsc::unbounded();
        Self {
            voice_enabled: Signal::new(true),
            status: Signal::new(MicrophoneStatus::Idle),
            level: Signal::new(super::provider_runtime::default_level()),
            level_active: Signal::new(false),
            generation: Signal::new(0),
            session: Signal::new(None),
            start_control: Signal::new(None),
            commands,
            selected_input_device_id: Signal::new(None),
            selected_input_device_label: Signal::new(None),
            input_volume_percent: Signal::new(100),
            recording_generation: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            push_to_talk_key: Signal::new(super::push_to_talk::PushToTalkKey::default()),
            push_to_talk_update: Signal::new(None),
            activation_mode: Signal::new(MicrophoneActivationMode::VoiceActivated),
            activation_runtime: std::sync::Arc::new(std::sync::Mutex::new(
                super::backend::ActivationConfig {
                    mode: MicrophoneActivationMode::VoiceActivated,
                    threshold: 0.2,
                    neural_threshold: 0.5,
                    activation_delay_us: 60_000,
                    release_delay_us: 250_000,
                },
            )),
            vad_threshold_percent: Signal::new(20),
            neural_vad_threshold_percent: Signal::new(50),
            denoise_mode: Signal::new(super::denoise::DenoiseMode::Off),
            denoise_pending: Signal::new(false),
            denoise_failed: Signal::new(false),
            denoise_runtime: std::sync::Arc::new(super::denoise::RuntimeSwitch::new(false)),
            active_capture: Signal::new(ActiveCapture::None),
            active_on_frame: Signal::new(None),
            active_uplink: Signal::new(None),
            target_bitrate_bps: Signal::new(
                super::backend::MicrophoneConfig::default().bitrate_bps,
            ),
        }
    }
}

#[cfg(test)]
mod tests;
