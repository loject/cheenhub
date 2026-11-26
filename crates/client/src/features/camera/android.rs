//! Android-захват камеры через Surface системного `MediaCodec`.

use super::backend::{
    CameraBackend, CameraCallbacks, CameraCodec, CameraConfig, CameraError, CameraSession,
    EncodedCameraFrame,
};
use crate::features::video_encoding::{
    AndroidSurfaceVideoEncoder, AndroidVideoCaptureSession, AndroidVideoEncodingManager,
    VideoEncoderConfig, VideoEncodingAcceleratorKind, VideoEncodingManager,
    android_video_capture_bridge,
};
use dioxus::logger::tracing::error;
use futures_util::future::LocalBoxFuture;
use std::{cell::Cell, rc::Rc, time::Duration};

/// Android backend Camera2.
pub(crate) struct AndroidCameraBackend;

impl CameraBackend for AndroidCameraBackend {
    fn start(
        &self,
        config: CameraConfig,
        callbacks: CameraCallbacks,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn CameraSession>, CameraError>> {
        Box::pin(async move {
            let preset = config.preset_spec();
            let bridge = android_video_capture_bridge().map_err(CameraError::new)?;
            if callbacks.start_control.is_cancelled() {
                return Err(CameraError::new("Запуск камеры отменён."));
            }
            bridge
                .request_camera_permission()
                .await
                .map_err(CameraError::new)?;
            if callbacks.start_control.is_cancelled() {
                dioxus::prelude::debug!(
                    "Android camera startup cancelled before encoder allocation"
                );
                return Err(CameraError::new("Запуск камеры отменён."));
            }
            let lease = bridge.reserve_camera().await.map_err(CameraError::new)?;
            if callbacks.start_control.is_cancelled() {
                return Err(CameraError::new("Запуск камеры отменён."));
            }
            let target = callbacks.on_frame.clone();
            let encoder = AndroidVideoEncodingManager
                .create_encoder(
                    VideoEncodingAcceleratorKind::Native,
                    VideoEncoderConfig::vp9(
                        preset.width,
                        preset.height,
                        preset.max_fps,
                        preset.bitrate_bps,
                    ),
                    Rc::new(move |f| {
                        target(EncodedCameraFrame {
                            sequence: f.sequence,
                            timestamp_us: f.timestamp_us,
                            duration_us: f.duration_us,
                            codec: CameraCodec::Vp9,
                            key_frame: f.key_frame,
                            width: f.width,
                            height: f.height,
                            bytes: f.bytes,
                        })
                    }),
                )
                .await
                .map_err(|e| CameraError::new(e.to_string()))?;
            let encoder = Rc::new(encoder);
            if callbacks.start_control.is_cancelled() {
                return Err(CameraError::new("Запуск камеры отменён."));
            }
            let control = callbacks.start_control.clone();
            let capture = bridge
                .start_camera(
                    lease,
                    encoder.clone(),
                    preset.width,
                    preset.height,
                    preset.max_fps,
                    callbacks.on_ended,
                    Box::new(move |capture| {
                        control.register_cleanup(move || {
                            drop(capture.stop());
                        });
                    }),
                )
                .await
                .map_err(CameraError::new)?;
            let session = Rc::new(AndroidCameraSession {
                encoder,
                capture,
                stopped: Rc::new(Cell::new(false)),
            });
            if callbacks.start_control.is_cancelled() {
                session.stop().await?;
                return Err(CameraError::new("Запуск камеры отменён."));
            }
            session.start_drain();
            Ok(session as Rc<dyn CameraSession>)
        })
    }
}

struct AndroidCameraSession {
    encoder: Rc<AndroidSurfaceVideoEncoder>,
    capture: Rc<dyn AndroidVideoCaptureSession>,
    stopped: Rc<Cell<bool>>,
}
impl AndroidCameraSession {
    fn start_drain(&self) {
        let encoder = self.encoder.clone();
        let stopped = self.stopped.clone();
        dioxus::prelude::spawn(async move {
            while !stopped.get() {
                if let Err(error) = encoder.drain() {
                    error!(error = %error, "Ошибка Android camera VP9 encoder");
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
    }
}
impl CameraSession for AndroidCameraSession {
    fn set_bitrate_bps(&self, bitrate_bps: u32) -> Result<(), CameraError> {
        self.encoder
            .set_bitrate_bps(bitrate_bps)
            .map_err(|error| CameraError::new(error.to_string()))
    }
    fn stop(&self) -> LocalBoxFuture<'static, Result<(), CameraError>> {
        self.stopped.set(true);
        let cleanup = self.capture.stop();
        Box::pin(async move { cleanup.await.map_err(CameraError::new) })
    }
}

impl Drop for AndroidCameraSession {
    fn drop(&mut self) {
        drop(self.stop());
    }
}
