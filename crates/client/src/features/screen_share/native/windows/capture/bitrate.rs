//! Смена целевого битрейта между кадрами без остановки WGC.

use super::{I420Frame, WindowsVp9Encoder, info};
use crate::features::video_encoding::EncodedVideoFrame;

/// Кодирует кадр или продолжает подготовку нового контекста до ключевого кадра.
pub(super) fn encode(
    encoder: &mut WindowsVp9Encoder,
    image: &I420Frame,
    timestamp_us: u64,
    current: &mut u32,
    desired: u32,
    fps: u32,
) -> Result<Vec<EncodedVideoFrame>, String> {
    if desired == *current && encoder.has_active_encoder() {
        encoder.cancel_bitrate_change();
        return encoder.encode(image, timestamp_us);
    }
    match encoder.replace_bitrate(image, timestamp_us, desired, fps)? {
        Some(packets) => {
            *current = desired;
            info!(
                bitrate_bps = desired,
                "Windows VP9 encoder switched at keyframe"
            );
            Ok(packets)
        }
        None => Ok(Vec::new()),
    }
}
