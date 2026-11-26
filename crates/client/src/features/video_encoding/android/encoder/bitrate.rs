//! Изменение битрейта действующего Android MediaCodec.

use super::{AndroidSurfaceVideoEncoder, JValue, VideoEncodingError, guard_media_jni, media_error};

impl AndroidSurfaceVideoEncoder {
    /// Изменяет целевой битрейт MediaCodec без замены входного Surface.
    pub(crate) fn set_bitrate_bps(&self, bitrate_bps: u32) -> Result<(), VideoEncodingError> {
        if self.closed.get() {
            return Err(VideoEncodingError::unavailable("VP9 MediaCodec уже закрыт"));
        }
        let bitrate = i32::try_from(bitrate_bps)
            .map_err(|_| VideoEncodingError::unavailable("Недопустимый битрейт VP9"))?;
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| media_error("Не удалось подключить поток обновления VP9", error))?;
        let bundle = guard_media_jni(
            &mut env,
            "Bundle.new",
            "Не удалось создать параметры VP9",
            |env| env.new_object("android/os/Bundle", "()V", &[]),
        )?;
        let key = guard_media_jni(
            &mut env,
            "Bundle.video-bitrate",
            "Не удалось создать ключ битрейта",
            |env| env.new_string("video-bitrate"),
        )?;
        guard_media_jni(
            &mut env,
            "Bundle.putInt",
            "Не удалось задать битрейт VP9",
            |env| {
                env.call_method(
                    &bundle,
                    "putInt",
                    "(Ljava/lang/String;I)V",
                    &[JValue::Object(&key), JValue::Int(bitrate)],
                )
            },
        )?;
        guard_media_jni(
            &mut env,
            "MediaCodec.setParameters",
            "MediaCodec отклонил новый битрейт VP9",
            |env| {
                env.call_method(
                    self.codec.as_obj(),
                    "setParameters",
                    "(Landroid/os/Bundle;)V",
                    &[JValue::Object(&bundle)],
                )
            },
        )?;
        dioxus::logger::tracing::debug!(bitrate_bps, "Android VP9 bitrate updated");
        Ok(())
    }
}
