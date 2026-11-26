//! Освобождение ресурсов браузерного микрофона до публикации сессии.
use super::super::backend::MicrophoneStartControl;
use super::*;

/// Владеет ресурсами незавершённого браузерного захвата до передачи их сессии.
pub(super) struct PendingCapture {
    control: MicrophoneStartControl,
    transferred: bool,
}

impl PendingCapture {
    /// Создаёт владельца ресурсов, связанных с одной попыткой запуска.
    pub(super) fn new(control: MicrophoneStartControl) -> Self {
        Self {
            control,
            transferred: false,
        }
    }
    /// Возвращает ошибку, если запуск уже отменён.
    pub(super) fn check(&self) -> Result<(), MicrophoneError> {
        if self.control.is_cancelled() {
            Err(MicrophoneError::new("Запуск микрофона отменён."))
        } else {
            Ok(())
        }
    }
    /// Регистрирует закрытие AudioContext, в том числе при позднем получении ресурса.
    pub(super) fn context(&self, context: &AudioContext) {
        let context = context.clone();
        self.control.register_cleanup(move || {
            match context.close() {
                Ok(promise) => wasm_bindgen_futures::spawn_local(async move {
                    if let Err(error) = JsFuture::from(promise).await { warn!(error = %js_error_message(error), "failed to close pending microphone audio context"); }
                }),
                Err(error) => warn!(error = %js_error_message(error), "failed to close pending microphone audio context"),
            }
        });
    }
    /// Регистрирует остановку всех дорожек полученного MediaStream.
    pub(super) fn stream(&self, stream: &MediaStream) {
        let stream = stream.clone();
        self.control
            .register_cleanup(move || stop_media_stream(&stream));
    }
    /// Регистрирует отключение аудиографа, порта и обработчиков событий.
    pub(super) fn graph(
        &self,
        source: &MediaStreamAudioSourceNode,
        worklet: &AudioWorkletNode,
        gain: Option<&GainNode>,
        port: &MessagePort,
        released: Rc<Cell<bool>>,
    ) {
        let source = source.clone();
        let worklet = worklet.clone();
        let gain = gain.cloned();
        let port = port.clone();
        self.control.register_cleanup(move || {
            released.set(true);
            worklet.set_onprocessorerror(None);
            port.set_onmessage(None);
            port.close();
            disconnect_audio_node(source.as_ref());
            disconnect_audio_node(worklet.as_ref());
            if let Some(gain) = gain {
                disconnect_audio_node(gain.as_ref());
            }
        });
    }
    /// Регистрирует закрытие encoder до передачи его активной сессии.
    pub(super) fn encoder(&self, encoder: &AudioEncoder) {
        let encoder = encoder.clone();
        self.control.register_cleanup(move || {
            super::super::browser_encoding::close_encoder_lossy(&encoder)
        });
    }
    /// Передаёт ответственность за очистку ресурсов созданной сессии.
    pub(super) fn transfer(&mut self) {
        self.control.disarm();
        self.transferred = true;
    }
}

impl Drop for PendingCapture {
    fn drop(&mut self) {
        if !self.transferred {
            self.control.cancel();
        }
    }
}
