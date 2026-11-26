//! Browser microphone backend orchestration.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::{info, warn};
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use js_sys::{Function, Reflect};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AudioContext, AudioNode, AudioWorkletNode, GainNode, MediaStream, MediaStreamAudioSourceNode,
    MessageEvent, MessagePort,
};

use super::backend::{
    MicrophoneBackend, MicrophoneCallbacks, MicrophoneCodec, MicrophoneConfig, MicrophoneError,
    MicrophoneSession,
};
use super::browser_bindings::{AudioEncoder, EncodedAudioChunk};
use super::browser_capture::{
    first_audio_track, log_selected_audio_track, request_microphone_stream,
};
use super::browser_encoding::{create_encoder, encoder_config, microphone_message_closure};
use super::browser_errors::js_error_message;
use super::browser_worker::{BrowserWorkerUplink, start_worker_uplink};
mod startup;

use super::browser_worklet::{
    connect_capture_graph, create_audio_context, create_worklet_node, load_worklet_module,
    worklet_chunk_ms, worklet_output_connected,
};

/// Browser microphone implementation backed by AudioWorklet and WebCodecs.
pub(crate) struct BrowserMicrophoneBackend;

impl MicrophoneBackend for BrowserMicrophoneBackend {
    fn start(
        &self,
        config: MicrophoneConfig,
        callbacks: MicrophoneCallbacks,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn MicrophoneSession>, MicrophoneError>> {
        async move { start_browser_session(config, callbacks).await }.boxed_local()
    }
}

struct BrowserMicrophoneSession {
    encoder: Option<AudioEncoder>,
    context: AudioContext,
    stream: MediaStream,
    source: MediaStreamAudioSourceNode,
    worklet: AudioWorkletNode,
    silent_gain: Option<GainNode>,
    port: Option<MessagePort>,
    uplink: Option<Rc<BrowserWorkerUplink>>,
    capture_released: Rc<Cell<bool>>,
    cleanup: RefCell<Option<LocalBoxFuture<'static, Result<(), MicrophoneError>>>>,
    _message_closure: Option<Closure<dyn FnMut(MessageEvent)>>,
    _processor_error_closure: Closure<dyn FnMut(JsValue)>,
    _output_closure: Option<Closure<dyn FnMut(EncodedAudioChunk)>>,
    _error_closure: Option<Closure<dyn FnMut(JsValue)>>,
    bitrate_bps: Rc<Cell<u32>>,
    input_gain: Rc<Cell<f32>>,
    denoise_control: super::browser_denoise::control::BrowserDenoiseControl,
}

impl MicrophoneSession for BrowserMicrophoneSession {
    fn set_activation_config(
        &self,
        config: super::backend::ActivationConfig,
    ) -> Result<(), MicrophoneError> {
        if let Some(uplink) = &self.uplink {
            uplink.set_activation_config(config)?;
        }
        Ok(())
    }

    fn stop_immediately(&self) {
        if self.capture_released.replace(true) {
            return;
        }

        if let Some(port) = &self.port {
            port.set_onmessage(None);
            port.close();
        }
        if let Some(uplink) = &self.uplink {
            uplink.stop();
        }
        self.worklet.set_onprocessorerror(None);
        disconnect_audio_node(self.source.as_ref());
        disconnect_audio_node(self.worklet.as_ref());
        if let Some(silent_gain) = &self.silent_gain {
            disconnect_audio_node(silent_gain.as_ref());
        }
        stop_media_stream(&self.stream);
        let encoder = self
            .encoder
            .as_ref()
            .map(|encoder| encoder.close().map_err(microphone_error))
            .transpose()
            .map(|_| ());
        let context = self
            .context
            .close()
            .map(JsFuture::from)
            .map_err(microphone_error);
        if let Err(error) = &encoder {
            warn!(%error, "failed to close microphone encoder");
        }
        if let Err(error) = &context {
            warn!(%error, "failed to close microphone audio context");
        }
        self.cleanup.replace(Some(
            async move {
                finish_cleanup(encoder, async move {
                    context?.await.map_err(microphone_error)?;
                    Ok(())
                })
                .await
            }
            .boxed_local(),
        ));
        info!("browser microphone capture stopped immediately");
    }

    fn stop(&self) -> LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        self.stop_immediately();
        self.cleanup
            .borrow_mut()
            .take()
            .unwrap_or_else(|| futures_util::future::ready(Ok(())).boxed_local())
    }

    fn set_bitrate_bps(
        &self,
        bitrate_bps: u32,
    ) -> LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        let result = self
            .uplink
            .as_ref()
            .map_or(Ok(()), |uplink| uplink.set_bitrate_bps(bitrate_bps));
        if result.is_ok() {
            self.bitrate_bps.set(bitrate_bps);
        }
        futures_util::future::ready(result).boxed_local()
    }

    fn set_denoise_mode(
        &self,
        mode: super::denoise::DenoiseMode,
        runtime: std::sync::Arc<super::denoise::RuntimeSwitch>,
    ) -> LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        self.denoise_control.set(mode, runtime)
    }

    fn set_input_gain(&self, input_gain: f32) -> Result<(), MicrophoneError> {
        self.input_gain.set(input_gain);
        if let Some(uplink) = &self.uplink {
            uplink.set_input_gain(input_gain);
        }
        Ok(())
    }
}

impl Drop for BrowserMicrophoneSession {
    fn drop(&mut self) {
        self.stop_immediately();
    }
}

async fn start_browser_session(
    config: MicrophoneConfig,
    callbacks: MicrophoneCallbacks,
) -> Result<Rc<dyn MicrophoneSession>, MicrophoneError> {
    validate_config(&config)?;
    ensure_browser_microphone_support()?;

    let control = callbacks.start_control.clone();
    let mut pending = startup::PendingCapture::new(control.clone());
    pending.check()?;
    let context = create_audio_context(config.sample_rate_hz)?;
    pending.context(&context);
    let sample_rate_hz = context.sample_rate().round().max(1.0) as u32;
    if sample_rate_hz != config.sample_rate_hz {
        return Err(MicrophoneError::new(format!(
            "Браузер создал аудиоконтекст {sample_rate_hz} Гц вместо необходимых {} Гц.",
            config.sample_rate_hz
        )));
    }
    load_worklet_module(&context).await?;
    pending.check()?;
    let browser_encoder_config = encoder_config(
        sample_rate_hz,
        config.channels,
        config.bitrate_bps,
        config.frame_duration_us,
    );
    verify_encoder_support(&browser_encoder_config).await?;
    pending.check()?;
    let stream = request_microphone_stream(config.clone(), &control).await?;
    pending.stream(&stream);
    pending.check()?;
    let track = first_audio_track(&stream)?;
    super::browser_capture::verify_noise_suppression(&track, config.browser_denoise_enabled)?;
    log_selected_audio_track(&track, config.device_id.as_deref());
    let source = context
        .create_media_stream_source(&stream)
        .map_err(microphone_error)?;
    let worklet = create_worklet_node(&context, sample_rate_hz, config.frame_duration_us)?;
    let silent_gain = create_silent_gain(&context)?;
    let capture_released = Rc::new(Cell::new(false));
    let port = worklet.port().map_err(microphone_error)?;
    pending.graph(
        &source,
        &worklet,
        silent_gain.as_ref(),
        &port,
        capture_released.clone(),
    );
    let worker_config = callbacks.uplink.clone();
    let processor_on_error = callbacks.on_error.clone();
    let input_gain = Rc::new(Cell::new(config.input_gain));
    let (encoder, uplink, retained_port, message_closure, output_closure, encoder_error_closure) =
        if let Some(worker_config) = worker_config {
            let worker = Rc::new(
                start_worker_uplink(
                    port.clone(),
                    &callbacks,
                    &config,
                    worker_config,
                    sample_rate_hz,
                )
                .await?,
            );
            pending.check()?;
            (None, Some(worker), None, None, None, None)
        } else {
            let browser_encoder = create_encoder(
                &browser_encoder_config,
                &config,
                callbacks.on_frame.clone(),
                callbacks.on_error.clone(),
            )?;
            pending.encoder(&browser_encoder.encoder);
            let message_closure = microphone_message_closure(
                browser_encoder.encoder.clone(),
                callbacks,
                config.clone(),
                sample_rate_hz,
                capture_released.clone(),
                browser_encoder.diagnostics.clone(),
                input_gain.clone(),
            );
            port.set_onmessage(Some(message_closure.as_ref().unchecked_ref()));
            port.start();
            (
                Some(browser_encoder.encoder),
                None,
                Some(port),
                Some(message_closure),
                Some(browser_encoder.output_closure),
                Some(browser_encoder.error_closure),
            )
        };

    let processor_error_closure = Closure::wrap(Box::new(move |error: JsValue| {
        let message = js_error_message(error);
        warn!(error = %message, "microphone audio worklet processor failed");
        processor_on_error(MicrophoneError::new(message));
    }) as Box<dyn FnMut(JsValue)>);
    worklet.set_onprocessorerror(Some(processor_error_closure.as_ref().unchecked_ref()));

    pending.check()?;
    connect_capture_graph(&source, &worklet, silent_gain.as_ref(), &context)?;
    JsFuture::from(context.resume().map_err(microphone_error)?)
        .await
        .map_err(microphone_error)?;
    pending.check()?;

    info!(
        sample_rate_hz,
        chunk_ms = worklet_chunk_ms(config.frame_duration_us),
        output_connected = worklet_output_connected(),
        "browser microphone audio worklet capture started"
    );
    let denoise_control = super::browser_denoise::control::BrowserDenoiseControl::new(
        track.clone(),
        uplink.clone(),
        capture_released.clone(),
        if config.browser_denoise_enabled {
            super::denoise::DenoiseMode::Browser
        } else if config.denoise_enabled {
            super::denoise::DenoiseMode::Rnnoise
        } else {
            super::denoise::DenoiseMode::Off
        },
    );
    pending.transfer();
    Ok(Rc::new(BrowserMicrophoneSession {
        denoise_control,
        encoder,
        context,
        stream,
        source,
        worklet,
        silent_gain,
        port: retained_port,
        uplink,
        capture_released,
        cleanup: RefCell::new(None),
        _message_closure: message_closure,
        _processor_error_closure: processor_error_closure,
        _output_closure: output_closure,
        _error_closure: encoder_error_closure,
        bitrate_bps: Rc::new(Cell::new(config.bitrate_bps)),
        input_gain,
    }))
}

fn create_silent_gain(context: &AudioContext) -> Result<Option<GainNode>, MicrophoneError> {
    if !worklet_output_connected() {
        return Ok(None);
    }

    let gain = context.create_gain().map_err(microphone_error)?;
    gain.gain().set_value(0.0);
    Ok(Some(gain))
}

fn validate_config(config: &MicrophoneConfig) -> Result<(), MicrophoneError> {
    if config.codec != MicrophoneCodec::Opus {
        return Err(MicrophoneError::new("Поддерживается только Opus микрофон."));
    }
    if config.channels != 1 {
        return Err(MicrophoneError::new("Поддерживается только моно микрофон."));
    }
    if !matches!(config.frame_duration_us, 10_000 | 20_000) {
        return Err(MicrophoneError::new(
            "Неподдерживаемая длительность кадра микрофона.",
        ));
    }
    Ok(())
}

async fn verify_encoder_support(encoder_config: &JsValue) -> Result<(), MicrophoneError> {
    let support = JsFuture::from(AudioEncoder::is_config_supported(encoder_config))
        .await
        .map_err(microphone_error)?;
    let supported = Reflect::get(&support, &JsValue::from_str("supported"))
        .map_err(microphone_error)?
        .as_bool()
        .unwrap_or(false);
    if !supported {
        return Err(MicrophoneError::new(
            "Браузер не поддерживает кодирование микрофона в Opus.",
        ));
    }
    Ok(())
}

fn ensure_browser_microphone_support() -> Result<(), MicrophoneError> {
    if !global_constructor_available("AudioContext")
        && !global_constructor_available("webkitAudioContext")
    {
        return Err(MicrophoneError::new(
            "Браузер не поддерживает AudioContext для захвата микрофона.",
        ));
    }
    if !global_constructor_available("AudioWorkletNode") {
        return Err(MicrophoneError::new(
            "Браузер не поддерживает AudioWorklet для захвата микрофона.",
        ));
    }
    if !global_constructor_available("AudioEncoder") {
        return Err(MicrophoneError::new(
            "Браузер не поддерживает кодирование микрофона через WebCodecs.",
        ));
    }
    Ok(())
}

fn global_constructor_available(name: &str) -> bool {
    Reflect::get(&js_sys::global(), &JsValue::from_str(name))
        .ok()
        .and_then(|value| value.dyn_into::<Function>().ok())
        .is_some()
}

fn stop_media_stream(stream: &MediaStream) {
    let tracks = stream.get_tracks();
    for i in 0..tracks.length() {
        if let Ok(track) = tracks.get(i).dyn_into::<web_sys::MediaStreamTrack>() {
            track.stop();
        }
    }
}

fn disconnect_audio_node(node: &AudioNode) {
    let _ = node.disconnect();
}

fn microphone_error(error: JsValue) -> MicrophoneError {
    MicrophoneError::new(js_error_message(error))
}

async fn finish_cleanup(
    encoder_result: Result<(), MicrophoneError>,
    context_close: impl std::future::Future<Output = Result<(), MicrophoneError>>,
) -> Result<(), MicrophoneError> {
    context_close.await.and(encoder_result)
}

#[cfg(test)]
mod tests;
