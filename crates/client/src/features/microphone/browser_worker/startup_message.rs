//! Формирование конфигурации запуска Dedicated Worker микрофона.
use super::*;

/// Формирует сообщение запуска worker с параметрами захвата и авторизованного uplink.
///
/// Возвращает ошибку при неподдерживаемой конфигурации или записи свойств JS.
pub(super) fn start_message(
    port: &MessagePort,
    config: &MicrophoneConfig,
    uplink: MicrophoneUplinkConfig,
    sample_rate_hz: u32,
) -> Result<Object, MicrophoneError> {
    let message = Object::new();
    set_property(&message, "kind", JsValue::from_str("start"))?;
    set_property(&message, "workletPort", JsValue::from(port.clone()))?;
    set_property(
        &message,
        "wasmBindgenUrl",
        JsValue::from_str(MICROPHONE_WORKER_WASM_BINDGEN_URL),
    )?;
    set_property(
        &message,
        "wasmUrl",
        JsValue::from_str(MICROPHONE_WORKER_WASM_URL),
    )?;
    set_property(
        &message,
        "realtimeUrl",
        JsValue::from_str(&uplink.realtime_url),
    )?;
    set_property(
        &message,
        "realtimeWebsocketUrl",
        JsValue::from_str(&uplink.realtime_websocket_url),
    )?;
    set_property(
        &message,
        "realtimeCertSha256",
        uplink
            .realtime_cert_sha256
            .as_deref()
            .map(JsValue::from_str)
            .unwrap_or(JsValue::NULL),
    )?;
    set_property(
        &message,
        "accessToken",
        JsValue::from_str(&uplink.access_token),
    )?;
    set_property(&message, "uplinkGrant", JsValue::from_str(&uplink.grant))?;
    set_property(&message, "roomId", JsValue::from_str(&uplink.room_id))?;
    set_property(
        &message,
        "senderSessionId",
        JsValue::from_str(&uplink.sender_session_id),
    )?;
    set_property(
        &message,
        "denoiseEnabled",
        JsValue::from_bool(config.denoise_enabled),
    )?;
    set_property(
        &message,
        "sampleRateHz",
        JsValue::from_f64(f64::from(sample_rate_hz)),
    )?;
    set_property(
        &message,
        "frameDurationUs",
        JsValue::from_f64(f64::from(config.frame_duration_us)),
    )?;
    set_property(
        &message,
        "diagnosticsEnabled",
        JsValue::from_bool(cfg!(feature = "browser-media-diagnostics")),
    )?;
    set_property(
        &message,
        "channels",
        JsValue::from_f64(f64::from(config.channels)),
    )?;
    set_property(
        &message,
        "bitrateBps",
        JsValue::from_f64(f64::from(config.bitrate_bps)),
    )?;
    set_property(
        &message,
        "activationMode",
        JsValue::from_str(match config.activation_mode {
            MicrophoneActivationMode::AlwaysActive => "always_active",
            MicrophoneActivationMode::VoiceActivated => "voice_activated",
            MicrophoneActivationMode::PushToTalk => {
                dioxus::prelude::warn!(
                    key_code = config.push_to_talk_key.code(),
                    recording = !config
                        .recording_generation
                        .load(std::sync::atomic::Ordering::Relaxed)
                        .is_multiple_of(2),
                    "browser rejected global push-to-talk configuration"
                );
                return Err(MicrophoneError::new(
                    "Глобальный Push-to-talk недоступен в браузере.",
                ));
            }
        }),
    )?;
    set_property(
        &message,
        "neuralThreshold",
        JsValue::from_f64(f64::from(config.neural_vad_threshold)),
    )?;
    set_property(
        &message,
        "denoiseRevision",
        JsValue::from_f64(
            config
                .denoise_enabled_live
                .as_ref()
                .map_or(0, |runtime| runtime.snapshot()) as f64,
        ),
    )?;
    set_property(
        &message,
        "vadThreshold",
        JsValue::from_f64(f64::from(config.vad_threshold)),
    )?;
    set_property(
        &message,
        "vadActivationDelayUs",
        JsValue::from_f64(f64::from(config.vad_activation_delay_us)),
    )?;
    set_property(
        &message,
        "vadReleaseDelayUs",
        JsValue::from_f64(f64::from(config.vad_release_delay_us)),
    )?;
    set_property(
        &message,
        "inputGain",
        JsValue::from_f64(f64::from(config.input_gain)),
    )?;
    Ok(message)
}
