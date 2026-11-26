//! Проверки жизненного цикла provider микрофона.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;

use super::{ActiveCapture, should_start_level_preview, should_stop_level_preview};
use crate::features::microphone::provider_runtime::stop_session_immediately;
use crate::features::microphone::{MicrophoneError, MicrophoneSession, MicrophoneStatus};

#[test]
fn muted_voice_preference_blocks_capture_after_leave_and_reconnect() {
    let dom = dioxus::prelude::VirtualDom::new(|| dioxus::prelude::rsx! {});
    dom.in_scope(dioxus::prelude::ScopeId::ROOT, || {
        let mut microphone = super::MicrophoneHandle::for_test();
        let (commands, mut received) = futures_channel::mpsc::unbounded();
        microphone.commands = commands;
        microphone.voice_enabled.set(false);
        let on_frame: crate::features::microphone::MicrophoneFrameCallback = Rc::new(|_| {});

        microphone.stop();
        assert!(matches!(
            received.try_recv(),
            Ok(super::MicrophoneCommand::Stop { .. })
        ));
        microphone.restart(on_frame.clone());
        microphone.start(on_frame);

        assert!(!microphone.voice_enabled());
        assert!(
            received.try_recv().is_err(),
            "muted microphone must not start capture"
        );
    });
}

struct TestSession {
    stopped_immediately: Rc<Cell<bool>>,
    async_stop_polled: Rc<Cell<bool>>,
    input_gain: Rc<Cell<f32>>,
}

impl MicrophoneSession for TestSession {
    fn stop_immediately(&self) {
        self.stopped_immediately.set(true);
    }

    fn stop(&self) -> futures_util::future::LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        let async_stop_polled = self.async_stop_polled.clone();
        async move {
            async_stop_polled.set(true);
            Ok(())
        }
        .boxed_local()
    }

    fn set_bitrate_bps(
        &self,
        _bitrate_bps: u32,
    ) -> futures_util::future::LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        async { Ok(()) }.boxed_local()
    }

    fn set_input_gain(&self, input_gain: f32) -> Result<(), MicrophoneError> {
        self.input_gain.set(input_gain);
        Ok(())
    }
}

#[test]
fn level_preview_starts_from_idle_and_terminal_errors_without_active_capture() {
    assert!(should_start_level_preview(
        &MicrophoneStatus::Idle,
        ActiveCapture::None
    ));
    assert!(should_start_level_preview(
        &MicrophoneStatus::PermissionDenied,
        ActiveCapture::None
    ));
    assert!(should_start_level_preview(
        &MicrophoneStatus::Error("ошибка захвата".to_owned()),
        ActiveCapture::None
    ));
}

#[test]
fn level_preview_does_not_duplicate_starting_or_live_capture() {
    assert!(!should_start_level_preview(
        &MicrophoneStatus::Starting,
        ActiveCapture::None
    ));
    assert!(!should_start_level_preview(
        &MicrophoneStatus::Live,
        ActiveCapture::None
    ));
}

#[test]
fn level_preview_does_not_replace_an_active_capture() {
    for active_capture in [ActiveCapture::Preview, ActiveCapture::Voice] {
        assert!(!should_start_level_preview(
            &MicrophoneStatus::PermissionDenied,
            active_capture
        ));
    }
}

#[test]
fn closing_settings_stops_only_preview_capture() {
    assert!(should_stop_level_preview(ActiveCapture::Preview));
    assert!(!should_stop_level_preview(ActiveCapture::Voice));
    assert!(!should_stop_level_preview(ActiveCapture::None));
}

#[test]
fn session_capture_is_released_without_polling_async_cleanup() {
    let stopped_immediately = Rc::new(Cell::new(false));
    let async_stop_polled = Rc::new(Cell::new(false));
    let session: Rc<dyn MicrophoneSession> = Rc::new(TestSession {
        stopped_immediately: stopped_immediately.clone(),
        async_stop_polled: async_stop_polled.clone(),
        input_gain: Rc::new(Cell::new(1.0)),
    });

    stop_session_immediately(Some(&session));

    assert!(stopped_immediately.get());
    assert!(!async_stop_polled.get());
}

#[test]
fn session_input_gain_update_keeps_capture_running() {
    let stopped_immediately = Rc::new(Cell::new(false));
    let input_gain = Rc::new(Cell::new(1.0));
    let session: Rc<dyn MicrophoneSession> = Rc::new(TestSession {
        stopped_immediately: stopped_immediately.clone(),
        async_stop_polled: Rc::new(Cell::new(false)),
        input_gain: input_gain.clone(),
    });

    session.set_input_gain(1.75).unwrap();

    assert_eq!(input_gain.get(), 1.75);
    assert!(!stopped_immediately.get());
}

#[test]
fn closing_preview_before_runtime_start_revokes_queued_capture() {
    let dom = VirtualDom::new(|| rsx! {});
    dom.in_scope(ScopeId::ROOT, || {
        let mut microphone = super::MicrophoneHandle::for_test();
        let (commands, mut received) = futures_channel::mpsc::unbounded();
        microphone.commands = commands;
        microphone.start_level_preview();
        microphone.stop_level_preview();
        let Ok(super::MicrophoneCommand::Start {
            operation_generation: start,
            ..
        }) = received.try_recv()
        else {
            panic!("expected preview startup");
        };
        let Ok(super::MicrophoneCommand::Stop {
            operation_generation: stop,
        }) = received.try_recv()
        else {
            panic!("expected preview cancellation");
        };
        assert!(stop > start);
        assert_eq!(*microphone.generation.peek(), stop);
        assert_eq!(*microphone.active_capture.peek(), ActiveCapture::None);
    });
}

#[test]
fn leaving_voice_releases_active_and_pending_capture_before_runtime_poll() {
    let dom = VirtualDom::new(|| rsx! {});
    dom.in_scope(ScopeId::ROOT, || {
        let mut microphone = super::MicrophoneHandle::for_test();
        let stopped = Rc::new(Cell::new(false));
        let polled = Rc::new(Cell::new(false));
        let cancelled = Rc::new(Cell::new(false));
        let control = super::super::backend::MicrophoneStartControl::default();
        let flag = cancelled.clone();
        control.register_cleanup(move || flag.set(true));
        microphone.start_control.set(Some(control));
        microphone.active_capture.set(ActiveCapture::Voice);
        microphone.status.set(MicrophoneStatus::Live);
        microphone.session.set(Some(Rc::new(TestSession {
            stopped_immediately: stopped.clone(),
            async_stop_polled: polled.clone(),
            input_gain: Rc::new(Cell::new(1.0)),
        })));
        microphone.stop_voice_capture();
        assert!(stopped.get());
        assert!(cancelled.get());
        assert!(!polled.get());
        assert!(microphone.session.peek().is_none());
        assert_eq!(microphone.status_untracked(), MicrophoneStatus::Idle);
    });
}

#[test]
fn leaving_voice_preserves_independent_preview() {
    let dom = VirtualDom::new(|| rsx! {});
    dom.in_scope(ScopeId::ROOT, || {
        let mut microphone = super::MicrophoneHandle::for_test();
        let control = super::super::backend::MicrophoneStartControl::default();
        microphone.start_control.set(Some(control.clone()));
        microphone.active_capture.set(ActiveCapture::Preview);
        microphone.stop_voice_capture();
        assert!(!control.is_cancelled());
        assert_eq!(*microphone.active_capture.peek(), ActiveCapture::Preview);
    });
}
