//! Native-захват микрофона через `cpal`.

mod config;
mod samples;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig, SupportedStreamConfig};
use dioxus::prelude::{debug, info, warn};
use futures_util::FutureExt;

use super::super::backend::{
    MicrophoneBackend, MicrophoneCallbacks, MicrophoneCodec, MicrophoneConfig, MicrophoneError,
    MicrophoneSession,
};
use super::encoding::{frame_samples, spawn_encoder_worker, spawn_event_relay};
use samples::capture_callback;

use super::device_key::parse_input_device_id;

const INPUT_BACKLOG_WARN_CHUNKS: usize = 24;

/// Native backend микрофона на базе `cpal` и libopus.
#[derive(Debug, Default)]
pub(super) struct CpalMicrophoneBackend;

impl MicrophoneBackend for CpalMicrophoneBackend {
    fn start(
        &self,
        config: MicrophoneConfig,
        callbacks: MicrophoneCallbacks,
    ) -> futures_util::future::LocalBoxFuture<
        'static,
        Result<Rc<dyn MicrophoneSession>, MicrophoneError>,
    > {
        async move { start_cpal_session(config, callbacks).await }.boxed_local()
    }
}

struct CpalMicrophoneSession {
    stream: RefCell<Option<Stream>>,
    closed: Arc<AtomicBool>,
    bitrate_bps: Arc<AtomicU32>,
    input_gain_bits: Arc<AtomicU32>,
}

impl MicrophoneSession for CpalMicrophoneSession {
    fn stop_immediately(&self) {
        self.closed.store(true, Ordering::Relaxed);
        self.stream.borrow_mut().take();
    }

    fn stop(&self) -> futures_util::future::LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        self.stop_immediately();
        async move {
            info!("native microphone capture stopped");
            Ok(())
        }
        .boxed_local()
    }

    fn set_bitrate_bps(
        &self,
        bitrate_bps: u32,
    ) -> futures_util::future::LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        self.bitrate_bps.store(bitrate_bps, Ordering::Relaxed);
        async move {
            debug!(bitrate_bps, "native microphone bitrate update queued");
            Ok(())
        }
        .boxed_local()
    }

    fn set_input_gain(&self, input_gain: f32) -> Result<(), MicrophoneError> {
        self.input_gain_bits
            .store(input_gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        debug!(input_gain, "native microphone input gain updated");
        Ok(())
    }
}

async fn start_cpal_session(
    config: MicrophoneConfig,
    callbacks: MicrophoneCallbacks,
) -> Result<Rc<dyn MicrophoneSession>, MicrophoneError> {
    validate_config(&config)?;

    let monitor =
        if config.activation_mode == super::super::backend::MicrophoneActivationMode::PushToTalk {
            let key = config.push_to_talk_key;
            let recording_generation = config.recording_generation.clone();
            Some(Arc::new(
                tokio::task::spawn_blocking(move || {
                    super::super::push_to_talk::platform::Monitor::start(key, recording_generation)
                })
                .await
                .map_err(|error| {
                    warn!(%error, "push-to-talk setup task failed");
                    MicrophoneError::new("Не удалось включить Push-to-talk. Попробуйте ещё раз.")
                })?
                .map_err(MicrophoneError::new)?,
            ))
        } else {
            None
        };
    if callbacks.start_control.is_cancelled() {
        return Err(MicrophoneError::new("Запуск микрофона отменён."));
    }
    let host = cpal::default_host();
    let device = input_device(&host, config.device_id.as_deref())?;
    let supported_config = select_input_config(&device, &config)?;
    let sample_format = supported_config.sample_format();
    if matches!(sample_format, SampleFormat::U8 | SampleFormat::I8) {
        warn!(
            sample_format = %sample_format,
            requested_sample_rate_hz = config.sample_rate_hz,
            "native microphone only supports eight-bit PCM at requested rate; capture may have audible quantization noise"
        );
    }
    let stream_config = supported_config.config();
    let input_channels = stream_config.channels.max(1);
    let input_sample_rate_hz = stream_config.sample_rate;
    let frame_samples = frame_samples(config.sample_rate_hz, config.frame_duration_us);

    let (pcm_sender, pcm_receiver) = mpsc::sync_channel(INPUT_BACKLOG_WARN_CHUNKS * 2);
    let (event_sender, event_receiver) = futures_channel::mpsc::unbounded();
    let closed = Arc::new(AtomicBool::new(false));
    let bitrate_bps = Arc::new(AtomicU32::new(config.bitrate_bps));
    let input_gain_bits = Arc::new(AtomicU32::new(config.input_gain.to_bits()));

    spawn_event_relay(event_receiver, callbacks);
    spawn_encoder_worker(
        config.clone(),
        super::pcm::Input {
            receiver: pcm_receiver,
            monitor: monitor.clone(),
        },
        event_sender,
        closed.clone(),
        bitrate_bps.clone(),
        input_gain_bits.clone(),
        frame_samples,
    );

    let stream = build_input_stream(
        &device,
        &stream_config,
        sample_format,
        input_channels,
        super::pcm::Capture {
            sender: pcm_sender,
            monitor,
        },
        closed.clone(),
    )?;
    stream.play().map_err(cpal_error)?;

    info!(
        sample_rate_hz = input_sample_rate_hz,
        channels = input_channels,
        sample_format = %sample_format,
        frame_samples,
        "native microphone cpal capture started"
    );
    Ok(Rc::new(CpalMicrophoneSession {
        stream: RefCell::new(Some(stream)),
        closed,
        bitrate_bps,
        input_gain_bits,
    }))
}

fn validate_config(config: &MicrophoneConfig) -> Result<(), MicrophoneError> {
    if config.codec != MicrophoneCodec::Opus {
        return Err(MicrophoneError::new(
            "Native-микрофон поддерживает только Opus.",
        ));
    }
    if config.channels != 1 {
        return Err(MicrophoneError::new(
            "Native-микрофон поддерживает только mono.",
        ));
    }
    if config.sample_rate_hz != 48_000 {
        return Err(MicrophoneError::new(
            "Native-микрофон сейчас поддерживает только 48000 Гц без resampling.",
        ));
    }
    Ok(())
}

fn input_device(
    host: &cpal::Host,
    device_id: Option<&str>,
) -> Result<cpal::Device, MicrophoneError> {
    let Some(device_id) = device_id.filter(|device_id| !device_id.is_empty()) else {
        return host
            .default_input_device()
            .ok_or_else(|| MicrophoneError::new("Системный микрофон по умолчанию не найден."));
    };

    if let Some((ordinal, label)) = parse_input_device_id(device_id) {
        if let Some(device) = find_input_device(host, |device_ordinal, name| {
            device_ordinal == ordinal && name == label
        })? {
            return Ok(device);
        }

        warn!(
            selected_device_ordinal = ordinal,
            selected_device = label,
            "keyed native microphone input device is unavailable; falling back to label lookup"
        );
        if let Some(device) = find_input_device(host, |_, name| name == label)? {
            return Ok(device);
        }
    }

    let device = find_input_device(host, |_, name| name == device_id)?;
    device.ok_or_else(|| {
        MicrophoneError::new("Выбранный native-микрофон недоступен. Проверьте устройство ввода.")
    })
}

fn find_input_device(
    host: &cpal::Host,
    mut matches: impl FnMut(usize, &str) -> bool,
) -> Result<Option<cpal::Device>, MicrophoneError> {
    let devices = host.input_devices().map_err(cpal_error)?;
    for (ordinal, device) in devices.enumerate() {
        let name = match device
            .description()
            .map(|description| description.name().to_owned())
        {
            Ok(name) => name,
            Err(error) => {
                debug!(
                    error = %error,
                    "skipped native microphone input device without readable name"
                );
                continue;
            }
        };
        if matches(ordinal, &name) {
            return Ok(Some(device));
        }
    }

    Ok(None)
}

fn select_input_config(
    device: &cpal::Device,
    config: &MicrophoneConfig,
) -> Result<SupportedStreamConfig, MicrophoneError> {
    let target_rate = config.sample_rate_hz;
    let supported_configs = device.supported_input_configs().map_err(cpal_error)?;
    config::select(supported_configs, target_rate, u16::from(config.channels)).ok_or_else(|| {
        MicrophoneError::new(format!(
            "Native-микрофон не поддерживает {} Гц для захвата голоса.",
            config.sample_rate_hz
        ))
    })
}

fn build_input_stream(
    device: &cpal::Device,
    stream_config: &StreamConfig,
    sample_format: SampleFormat,
    input_channels: u16,
    pcm_sender: super::pcm::Capture,
    closed: Arc<AtomicBool>,
) -> Result<Stream, MicrophoneError> {
    let err_fn = move |error| {
        warn!(
            error = %error,
            "native microphone cpal stream failed"
        );
    };
    let stream = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            *stream_config,
            capture_callback::<f32>(input_channels, pcm_sender, closed),
            err_fn,
            None,
        ),
        SampleFormat::F64 => device.build_input_stream(
            *stream_config,
            capture_callback::<f64>(input_channels, pcm_sender, closed),
            err_fn,
            None,
        ),
        SampleFormat::I8 => device.build_input_stream(
            *stream_config,
            capture_callback::<i8>(input_channels, pcm_sender, closed),
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            *stream_config,
            capture_callback::<i16>(input_channels, pcm_sender, closed),
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_input_stream(
            *stream_config,
            capture_callback::<i32>(input_channels, pcm_sender, closed),
            err_fn,
            None,
        ),
        SampleFormat::U8 => device.build_input_stream(
            *stream_config,
            capture_callback::<u8>(input_channels, pcm_sender, closed),
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            *stream_config,
            capture_callback::<u16>(input_channels, pcm_sender, closed),
            err_fn,
            None,
        ),
        SampleFormat::U32 => device.build_input_stream(
            *stream_config,
            capture_callback::<u32>(input_channels, pcm_sender, closed),
            err_fn,
            None,
        ),
        _ => {
            return Err(MicrophoneError::new(format!(
                "Native-микрофон вернул неподдерживаемый sample format: {sample_format}."
            )));
        }
    };
    stream.map_err(cpal_error)
}

fn cpal_error(error: impl std::fmt::Display) -> MicrophoneError {
    MicrophoneError::new(format!("Native audio backend cpal вернул ошибку: {error}"))
}
