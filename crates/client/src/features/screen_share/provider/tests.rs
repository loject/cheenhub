use super::{ScreenShareHandle, deliver_start_result};
use crate::features::screen_share::backend::{
    ScreenShareBackend, ScreenShareCallbacks, ScreenShareCaptureSource, ScreenShareError,
    ScreenShareSession, ScreenShareStartControl, ScreenShareStartRequest,
};
use crate::features::screen_share::source_picker::ScreenShareSelection;
use cheenhub_contracts::ServerLimits;
use dioxus::prelude::*;
use futures_channel::oneshot;
use futures_util::{FutureExt, future::LocalBoxFuture};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct TestSession(Rc<Cell<usize>>);

impl ScreenShareSession for TestSession {
    fn set_bitrate_bps(&self, _: u32) -> Result<(), ScreenShareError> {
        Ok(())
    }
    fn take_audio_frames(
        &self,
    ) -> Option<
        futures_channel::mpsc::Receiver<
            crate::features::screen_share::backend::EncodedScreenAudioFrame,
        >,
    > {
        None
    }

    fn stop(
        &self,
    ) -> futures_util::future::LocalBoxFuture<
        'static,
        Result<(), crate::features::screen_share::backend::ScreenShareError>,
    > {
        self.0.set(self.0.get() + 1);
        Box::pin(async { Ok(()) })
    }
}

#[test]
fn late_start_result_is_stopped_when_provider_receiver_was_dropped() {
    let stop_count = Rc::new(Cell::new(0));
    let session: Rc<dyn ScreenShareSession> = Rc::new(TestSession(stop_count.clone()));
    let control = ScreenShareStartControl::default();
    let (sender, receiver) = oneshot::channel();
    drop(receiver);

    deliver_start_result(Ok(session), control, sender)
        .now_or_never()
        .expect("result delivery and cleanup should finish immediately");

    assert_eq!(stop_count.get(), 1);
}

#[test]
fn cancelled_start_result_is_stopped_before_reaching_provider() {
    let stop_count = Rc::new(Cell::new(0));
    let session: Rc<dyn ScreenShareSession> = Rc::new(TestSession(stop_count.clone()));
    let control = ScreenShareStartControl::default();
    control.cancel();
    let (sender, receiver) = oneshot::channel();

    deliver_start_result(Ok(session), control, sender)
        .now_or_never()
        .expect("cancelled result cleanup should finish immediately");

    assert_eq!(stop_count.get(), 1);
    assert!(
        receiver
            .now_or_never()
            .expect("cancelled result was delivered")
            .expect("result channel remains open")
            .is_ok()
    );
}

#[test]
fn stopping_with_picker_open_discards_pending_confirmation() {
    let dom = VirtualDom::new(|| rsx! {});
    dom.in_scope(ScopeId::ROOT, || {
        let mut handle = ScreenShareHandle::for_test();
        handle.picker_open.set(true);
        handle.pending_on_frame.replace(Some(Rc::new(|_| {})));

        handle.stop();

        assert!(!*handle.picker_open.peek());
        assert!(handle.pending_on_frame.borrow().is_none());
    });
}

#[test]
fn confirming_screen_share_uses_the_latest_bitrate_limit() {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let mut dom = VirtualDom::new(|| rsx! {});
    dom.rebuild_in_place();
    let handle = dom.in_scope(ScopeId::ROOT, || {
        let mut handle = ScreenShareHandle::for_test();
        handle.backend = Rc::new(RecordingBackend(requests.clone()));
        handle.pending_on_frame.replace(Some(Rc::new(|_| {})));
        handle.set_limits(Some(ServerLimits {
            audio_bitrate_max_bps: 64_000,
            camera_bitrate_max_bps: 2_000_000,
            screen_share_bitrate_max_bps: 4_000_000,
        }));
        let selection = ScreenShareSelection {
            bitrate_bps: 6_000_000,
            automatic_bitrate: false,
            ..ScreenShareSelection::browser_default()
        };

        handle.start_selected(selection);
        handle
    });
    let _ = dom.wait_for_work().now_or_never();
    dom.render_immediate_to_vec();

    let requests = requests.borrow();
    let [request] = requests.as_slice() else {
        panic!("один запрос на захват экрана");
    };
    let ScreenShareCaptureSource::PlatformDefault {
        target: Some(target),
    } = &request.source
    else {
        panic!("запрос должен содержать выбранное качество");
    };
    assert_eq!(request.config.automatic_bitrate_bps, 4_000_000);
    assert_eq!(target.bitrate_bps, 4_000_000);
    assert!(request.config.preset_for_target(target).is_some());
    assert_eq!(
        handle.last_selection.peek().as_ref().unwrap().bitrate_bps,
        6_000_000
    );
}

struct RecordingBackend(Rc<RefCell<Vec<ScreenShareStartRequest>>>);

impl ScreenShareBackend for RecordingBackend {
    fn start(
        &self,
        request: ScreenShareStartRequest,
        _callbacks: ScreenShareCallbacks,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn ScreenShareSession>, ScreenShareError>> {
        self.0.borrow_mut().push(request);
        let session: Rc<dyn ScreenShareSession> = Rc::new(TestSession(Rc::new(Cell::new(0))));
        futures_util::future::ready(Ok(session)).boxed_local()
    }
}

struct TestScreenShareBackend;

impl ScreenShareBackend for TestScreenShareBackend {
    fn start(
        &self,
        _request: ScreenShareStartRequest,
        _callbacks: ScreenShareCallbacks,
    ) -> futures_util::future::LocalBoxFuture<
        'static,
        Result<Rc<dyn ScreenShareSession>, ScreenShareError>,
    > {
        Box::pin(async move {
            Err(ScreenShareError::new(
                "Демонстрация экрана недоступна в тестах.",
            ))
        })
    }
}

impl ScreenShareHandle {
    /// Создаёт handle демонстрации экрана с нейтральным состоянием для unit-тестов.
    pub(crate) fn for_test() -> Self {
        Self {
            audio_state: Signal::new(super::super::backend::ScreenShareAudioState::Off),
            provider_scope: super::ScopeId::ROOT,
            status: Signal::new(super::ScreenShareStatus::Idle),
            session: Signal::new(None),
            generation: Signal::new(0),
            start_control: Signal::new(None),
            backend: Rc::new(TestScreenShareBackend),
            toast: super::ToastHandle::for_test(),
            picker_open: Signal::new(false),
            last_selection: Signal::new(None),
            pending_on_frame: Rc::new(RefCell::new(None)),
            limits: Signal::new(Option::<ServerLimits>::None),
            requested_bitrate: Signal::new(None),
        }
    }
}

#[test]
fn active_manual_bitrate_is_restored_after_tier_upgrade() {
    let dom = VirtualDom::new(|| rsx! {});
    dom.in_scope(ScopeId::ROOT, || {
        struct RecordingSession(Rc<RefCell<Vec<u32>>>);
        impl ScreenShareSession for RecordingSession {
            fn set_bitrate_bps(&self, bitrate_bps: u32) -> Result<(), ScreenShareError> {
                self.0.borrow_mut().push(bitrate_bps);
                Ok(())
            }
            fn stop(&self) -> LocalBoxFuture<'static, Result<(), ScreenShareError>> {
                futures_util::future::ready(Ok(())).boxed_local()
            }
        }
        let mut handle = ScreenShareHandle::for_test();
        let rates = Rc::new(RefCell::new(Vec::new()));
        handle.requested_bitrate.set(Some(4_000_000));
        handle
            .session
            .set(Some(Rc::new(RecordingSession(rates.clone()))));
        handle.set_limits(Some(ServerLimits {
            audio_bitrate_max_bps: 32_000,
            camera_bitrate_max_bps: 700_000,
            screen_share_bitrate_max_bps: 1_500_000,
        }));
        handle.set_limits(Some(ServerLimits {
            audio_bitrate_max_bps: 96_000,
            camera_bitrate_max_bps: 3_000_000,
            screen_share_bitrate_max_bps: 6_000_000,
        }));
        assert_eq!(&*rates.borrow(), &[1_500_000, 4_000_000]);
        assert_eq!(*handle.requested_bitrate.peek(), Some(4_000_000));
    });
}

#[test]
fn failed_bitrate_update_marks_screen_share_failed_and_releases_session() {
    struct FailingSession;
    impl ScreenShareSession for FailingSession {
        fn set_bitrate_bps(&self, _: u32) -> Result<(), ScreenShareError> {
            Err(ScreenShareError::new("encoder rejected bitrate"))
        }
        fn stop(&self) -> LocalBoxFuture<'static, Result<(), ScreenShareError>> {
            Box::pin(async { Ok(()) })
        }
    }
    let dom = VirtualDom::new(|| rsx! {});
    dom.in_scope(ScopeId::ROOT, || {
        let mut handle = ScreenShareHandle::for_test();
        handle.session.set(Some(Rc::new(FailingSession)));
        handle.status.set(super::ScreenShareStatus::Live);
        let limits = ServerLimits {
            audio_bitrate_max_bps: 32_000,
            camera_bitrate_max_bps: 700_000,
            screen_share_bitrate_max_bps: 1_500_000,
        };

        handle.set_limits(Some(limits));

        assert!(matches!(
            handle.status(),
            super::ScreenShareStatus::Error(_)
        ));
        assert!(handle.session.peek().is_none());
        assert_eq!(handle.limits(), Some(limits));
        assert_eq!(*handle.generation.peek(), 1);
    });
}

#[test]
fn stop_revokes_active_capture_before_cleanup_future_is_polled() {
    struct Session(Rc<std::cell::Cell<bool>>);
    impl ScreenShareSession for Session {
        fn set_bitrate_bps(&self, _: u32) -> Result<(), ScreenShareError> {
            Ok(())
        }
        fn stop(&self) -> LocalBoxFuture<'static, Result<(), ScreenShareError>> {
            self.0.set(true);
            futures_util::future::pending().boxed_local()
        }
    }
    let dom = VirtualDom::new(|| rsx! {});
    dom.in_scope(ScopeId::ROOT, || {
        let stopped = Rc::new(std::cell::Cell::new(false));
        let mut handle = ScreenShareHandle::for_test();
        handle.session.set(Some(Rc::new(Session(stopped.clone()))));
        handle.status.set(super::ScreenShareStatus::Live);
        handle.stop();
        assert!(stopped.get());
        assert!(handle.session.peek().is_none());
        assert_eq!(handle.status(), super::ScreenShareStatus::Idle);
    });
}

#[test]
fn cancellation_stops_delivered_capture_before_provider_observes_it() {
    struct PendingSession(Rc<std::cell::Cell<bool>>);
    impl ScreenShareSession for PendingSession {
        fn set_bitrate_bps(&self, _: u32) -> Result<(), ScreenShareError> {
            Ok(())
        }
        fn stop(&self) -> LocalBoxFuture<'static, Result<(), ScreenShareError>> {
            self.0.set(true);
            Box::pin(async { Ok(()) })
        }
    }
    let stopped = Rc::new(std::cell::Cell::new(false));
    let session = Rc::new(PendingSession(stopped.clone()));
    let control = ScreenShareStartControl::default();
    let (sender, receiver) = futures_channel::oneshot::channel();

    futures_util::FutureExt::now_or_never(deliver_start_result(
        Ok(session),
        control.clone(),
        sender,
    ))
    .unwrap();
    assert!(!stopped.get());
    drop(receiver);
    control.cancel();

    assert!(stopped.get());
}

#[test]
fn startup_failure_after_backend_cleanup_reaches_provider() {
    struct FailedStart;
    impl ScreenShareBackend for FailedStart {
        fn start(
            &self,
            _: ScreenShareStartRequest,
            callbacks: ScreenShareCallbacks,
        ) -> LocalBoxFuture<'static, Result<Rc<dyn ScreenShareSession>, ScreenShareError>> {
            async move {
                callbacks.start_control.cancel();
                Err(ScreenShareError::new("capture failed"))
            }
            .boxed_local()
        }
    }
    let mut dom = VirtualDom::new(|| rsx! {});
    dom.rebuild_in_place();
    let handle = dom.in_scope(ScopeId::ROOT, || {
        let mut handle = ScreenShareHandle::for_test();
        handle.backend = Rc::new(FailedStart);
        handle.pending_on_frame.replace(Some(Rc::new(|_| {})));
        handle.start_selected(ScreenShareSelection::browser_default());
        handle
    });
    for _ in 0..4 {
        let _ = dom.wait_for_work().now_or_never();
        dom.render_immediate_to_vec();
    }
    assert!(matches!(
        &*handle.status.peek(),
        super::ScreenShareStatus::Error(_)
    ));
    assert!(handle.start_control.peek().is_none());
    assert!(handle.session.peek().is_none());
}

#[test]
fn cancelled_successful_start_does_not_leave_provider_starting() {
    struct CancelledStart(Rc<Cell<usize>>);
    impl ScreenShareBackend for CancelledStart {
        fn start(
            &self,
            _: ScreenShareStartRequest,
            callbacks: ScreenShareCallbacks,
        ) -> LocalBoxFuture<'static, Result<Rc<dyn ScreenShareSession>, ScreenShareError>> {
            let stopped = self.0.clone();
            async move {
                callbacks.start_control.cancel();
                Ok(Rc::new(TestSession(stopped)) as Rc<dyn ScreenShareSession>)
            }
            .boxed_local()
        }
    }
    let stopped = Rc::new(Cell::new(0));
    let mut dom = VirtualDom::new(|| rsx! {});
    dom.rebuild_in_place();
    let handle = dom.in_scope(ScopeId::ROOT, || {
        let mut handle = ScreenShareHandle::for_test();
        handle.backend = Rc::new(CancelledStart(stopped.clone()));
        handle.pending_on_frame.replace(Some(Rc::new(|_| {})));
        handle.start_selected(ScreenShareSelection::browser_default());
        handle
    });
    for _ in 0..4 {
        let _ = dom.wait_for_work().now_or_never();
        dom.render_immediate_to_vec();
    }
    assert_eq!(*handle.status.peek(), super::ScreenShareStatus::Idle);
    assert!(handle.start_control.peek().is_none());
    assert!(handle.session.peek().is_none());
    assert_eq!(stopped.get(), 1);
}
