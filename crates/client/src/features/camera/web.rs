//! Browser-backend камеры.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::warn;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::MediaStream;

use crate::features::video_encoding::{
    BrowserVideoEncoder, BrowserVideoEncoderHandle, BrowserVideoEncodingManager,
    BrowserVideoFrameReader, BrowserVideoFrameReaderHandle, EncodedVideoFrame, VideoCodec,
    VideoEncoderConfig, VideoEncodingAcceleratorKind, VideoEncodingError, VideoEncodingManager,
    VideoFrameEncoder, VideoFrameRateGate,
};

use super::backend::{
    CameraBackend, CameraCallbacks, CameraCodec, CameraConfig, CameraError, CameraErrorKind,
    CameraSession, EncodedCameraFrame,
};
use super::browser_capture::{first_video_track, log_selected_video_track, request_camera_stream};

const KEY_FRAME_INTERVAL_SECONDS: u32 = 2;
const UNSUPPORTED_CAMERA_MESSAGE: &str = concat!(
    "Этот браузер не поддерживает камеру в CheenHub. ",
    "Воспользуйтесь браузером на базе Chromium или нативным клиентом."
);

/// Реализация браузерной камеры на основе `getUserMedia` и WebCodecs.
pub(crate) struct WebCameraBackend;

impl CameraBackend for WebCameraBackend {
    fn start(
        &self,
        config: CameraConfig,
        callbacks: CameraCallbacks,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn CameraSession>, CameraError>> {
        async move { start_browser_session(config, callbacks).await }.boxed_local()
    }
}

struct BrowserCameraSession {
    encoder: BrowserVideoEncoder,
    stream: MediaStream,
    frame_reader: BrowserVideoFrameReaderHandle,
    closed: Rc<Cell<bool>>,
    desired_bitrate: Rc<Cell<u32>>,
}

impl CameraSession for BrowserCameraSession {
    fn set_bitrate_bps(&self, bitrate_bps: u32) -> Result<(), CameraError> {
        self.desired_bitrate.set(bitrate_bps);
        Ok(())
    }
    fn stop(&self) -> LocalBoxFuture<'static, Result<(), CameraError>> {
        let result = if self.closed.replace(true) {
            Ok(())
        } else {
            stop_media_stream(&self.stream);
            self.frame_reader.stop();
            self.encoder.close().map_err(camera_video_encoding_error)
        };
        futures_util::future::ready(result).boxed_local()
    }
}

impl Drop for BrowserCameraSession {
    fn drop(&mut self) {
        drop(self.stop());
    }
}

struct PendingCapture(super::backend::CameraStartControl, bool);
impl Drop for PendingCapture {
    fn drop(&mut self) {
        if !self.1 {
            self.0.cancel();
        }
    }
}

fn check_start(control: &super::backend::CameraStartControl) -> Result<(), CameraError> {
    if control.is_cancelled() {
        Err(CameraError::new("Запуск камеры отменён."))
    } else {
        Ok(())
    }
}

async fn start_browser_session(
    config: CameraConfig,
    callbacks: CameraCallbacks,
) -> Result<Rc<dyn CameraSession>, CameraError> {
    if config.codec != CameraCodec::Vp9 {
        return Err(CameraError::new("Поддерживается только VP9 камера."));
    }
    ensure_browser_camera_support()?;

    let control = callbacks.start_control.clone();
    let mut pending = PendingCapture(control.clone(), false);
    check_start(&control)?;
    let stream = request_camera_stream(&config).await?;
    let pending_stream = stream.clone();
    control.register_cleanup(move || stop_media_stream(&pending_stream));
    check_start(&control)?;
    let track = match first_video_track(&stream) {
        Ok(track) => track,
        Err(error) => {
            stop_media_stream(&stream);
            return Err(error);
        }
    };
    log_selected_video_track(&track);
    let preset = config.preset_spec();
    let encoder_config = VideoEncoderConfig::vp9(
        preset.width,
        preset.height,
        preset.max_fps,
        preset.bitrate_bps,
    );
    ensure_video_encoder_available(&stream, encoder_config.clone()).await?;
    check_start(&control)?;

    let output_on_frame = callbacks.on_frame.clone();
    let on_video_frame = Rc::new(move |frame: EncodedVideoFrame| {
        output_on_frame(camera_frame_from_video(frame));
    });
    let manager = BrowserVideoEncodingManager;
    let encoder = match manager
        .create_encoder(
            VideoEncodingAcceleratorKind::WebCodecs,
            encoder_config.clone(),
            on_video_frame,
        )
        .await
    {
        Ok(encoder) => encoder,
        Err(error) => {
            stop_media_stream(&stream);
            return Err(camera_video_encoding_error(error));
        }
    };
    let pending_encoder = encoder.handle();
    control.register_cleanup(move || {
        let _ = pending_encoder.close();
    });
    check_start(&control)?;
    let (cancel_sender, cancel_receiver) = futures_channel::oneshot::channel();
    control.register_cleanup(move || {
        let _ = cancel_sender.send(());
    });
    let frame_reader = match BrowserVideoFrameReader::from_stream_cancellable(
        &track,
        &stream,
        Some(cancel_receiver),
    )
    .await
    {
        Ok(reader) => reader,
        Err(error) => {
            let _ = encoder.close();
            stop_media_stream(&stream);
            return Err(camera_video_encoding_error(error));
        }
    };
    let frame_reader_handle = frame_reader.handle();
    check_start(&control)?;
    control.disarm();
    pending.1 = true;

    let closed = Rc::new(Cell::new(false));
    let desired_bitrate = Rc::new(Cell::new(encoder_config.bitrate_bps));
    spawn_video_reader(
        stream.clone(),
        frame_reader,
        encoder.handle(),
        closed.clone(),
        callbacks,
        encoder_config,
        desired_bitrate.clone(),
    );

    Ok(Rc::new(BrowserCameraSession {
        encoder,
        stream,
        frame_reader: frame_reader_handle,
        closed,
        desired_bitrate,
    }))
}

async fn ensure_video_encoder_available(
    stream: &MediaStream,
    encoder_config: VideoEncoderConfig,
) -> Result<(), CameraError> {
    let manager = BrowserVideoEncodingManager;
    let available = match manager.available_accelerators(encoder_config).await {
        Ok(available) => available,
        Err(error) => {
            stop_media_stream(stream);
            return Err(camera_video_encoding_error(error));
        }
    };
    if !available
        .iter()
        .any(|encoder| encoder.kind == VideoEncodingAcceleratorKind::WebCodecs)
    {
        stop_media_stream(stream);
        return Err(CameraError::new(
            "Браузер не поддерживает кодирование камеры в VP9.",
        ));
    }

    Ok(())
}

fn ensure_browser_camera_support() -> Result<(), CameraError> {
    let manager = BrowserVideoEncodingManager;
    if !manager.browser_capture_pipeline_available() {
        return Err(CameraError::with_kind(
            UNSUPPORTED_CAMERA_MESSAGE,
            CameraErrorKind::UnsupportedBrowser,
        ));
    }

    Ok(())
}

fn spawn_video_reader(
    stream: MediaStream,
    reader: BrowserVideoFrameReader,
    encoder: BrowserVideoEncoderHandle,
    closed: Rc<Cell<bool>>,
    callbacks: CameraCallbacks,
    mut encoder_config: VideoEncoderConfig,
    desired_bitrate: Rc<Cell<u32>>,
) {
    spawn_local(async move {
        let frame_sequence = Rc::new(Cell::new(0_u64));
        let max_fps = encoder_config.frame_rate;
        let key_frame_interval_frames = max_fps.saturating_mul(KEY_FRAME_INTERVAL_SECONDS).max(1);
        let mut frame_rate_gate = VideoFrameRateGate::new(max_fps);
        while !closed.get() {
            let frame = match reader.read().await {
                Ok(Some(frame)) => frame,
                Ok(None) => break,
                Err(error) => {
                    warn!(%error, "failed to read camera frame");
                    break;
                }
            };
            if closed.get() {
                frame.close();
                break;
            }
            let bitrate = desired_bitrate.get();
            if encoder_config.bitrate_bps != bitrate {
                let mut next = encoder_config.clone();
                next.bitrate_bps = bitrate;
                if let Err(error) = encoder.reconfigure(&next).await {
                    warn!(%error, bitrate, "failed to reconfigure camera bitrate");
                    (callbacks.on_error)(camera_video_encoding_error(error));
                    frame.close();
                    break;
                }
                encoder_config = next;
                if closed.get() {
                    frame.close();
                    break;
                }
                if desired_bitrate.get() != bitrate {
                    frame.close();
                    continue;
                }
            }
            if !frame_rate_gate.accept(frame.timestamp_us()) {
                frame.close();
                continue;
            }
            let sequence = frame_sequence.get();
            frame_sequence.set(sequence.saturating_add(1));
            let key_frame = sequence.is_multiple_of(u64::from(key_frame_interval_frames));
            if let Err(error) = encoder.encode(&frame, key_frame) {
                warn!(%error, "failed to encode camera frame");
                frame.close();
                break;
            }
            frame.close();
        }

        finish_browser_capture(&stream, &encoder, &closed, &callbacks);
    });
}

fn finish_browser_capture(
    stream: &MediaStream,
    encoder: &BrowserVideoEncoderHandle,
    closed: &Rc<Cell<bool>>,
    callbacks: &CameraCallbacks,
) {
    if closed.replace(true) {
        return;
    }
    stop_media_stream(stream);
    if let Err(error) = encoder.close() {
        warn!(%error, "failed to close camera encoder after capture ended");
    }
    (callbacks.on_ended)();
}

fn camera_frame_from_video(frame: EncodedVideoFrame) -> EncodedCameraFrame {
    EncodedCameraFrame {
        sequence: frame.sequence,
        timestamp_us: frame.timestamp_us,
        duration_us: frame.duration_us,
        codec: match frame.codec {
            VideoCodec::Vp9 => CameraCodec::Vp9,
        },
        key_frame: frame.key_frame,
        width: frame.width,
        height: frame.height,
        bytes: frame.bytes,
    }
}

fn camera_video_encoding_error(error: VideoEncodingError) -> CameraError {
    if error.is_unsupported() {
        CameraError::with_kind(
            UNSUPPORTED_CAMERA_MESSAGE,
            CameraErrorKind::UnsupportedBrowser,
        )
    } else {
        CameraError::new(error.to_string())
    }
}

fn stop_media_stream(stream: &MediaStream) {
    let tracks = stream.get_tracks();
    for i in 0..tracks.length() {
        if let Ok(track) = tracks.get(i).dyn_into::<web_sys::MediaStreamTrack>() {
            track.stop();
        }
    }
}
