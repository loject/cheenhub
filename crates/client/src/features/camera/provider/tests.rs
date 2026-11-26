//! Тестовые реализации камеры для проверок голосовых подключений.

use super::super::backend::{CameraCallbacks, CameraError};
use super::*;

struct TestCameraBackend;

impl CameraBackend for TestCameraBackend {
    fn start(
        &self,
        _config: CameraConfig,
        _callbacks: CameraCallbacks,
    ) -> futures_util::future::LocalBoxFuture<'static, Result<Rc<dyn CameraSession>, CameraError>>
    {
        Box::pin(async move {
            Err(CameraError::new("Камера недоступна в тестах."))
        })
    }
}

impl CameraHandle {
    /// Создаёт handle камеры с нейтральным состоянием для unit-тестов.
    pub(crate) fn for_test() -> Self {
        Self {
            status: Signal::new(CameraStatus::Idle),
            session: Signal::new(None),
            generation: Signal::new(0),
            start_control: Signal::new(None),
            provider_scope: ScopeId::ROOT,
            backend: Rc::new(TestCameraBackend),
            toast: ToastHandle::for_test(),
            limits: Signal::new(Option::<ServerLimits>::None),
        }
    }
}

#[test]
fn failed_bitrate_update_marks_camera_failed_and_releases_session() {
    struct FailingSession;
    impl CameraSession for FailingSession {
        fn set_bitrate_bps(&self, _: u32) -> Result<(), CameraError> {
            Err(CameraError::new("encoder rejected bitrate"))
        }
        fn stop(&self) -> futures_util::future::LocalBoxFuture<'static, Result<(), CameraError>> {
            Box::pin(async { Ok(()) })
        }
    }
    let dom = VirtualDom::new(|| rsx! {});
    dom.in_scope(ScopeId::ROOT, || {
        let mut handle = CameraHandle::for_test();
        handle.session.set(Some(Rc::new(FailingSession)));
        handle.status.set(CameraStatus::Live);
        let limits = ServerLimits {
            audio_bitrate_max_bps: 32_000,
            camera_bitrate_max_bps: 700_000,
            screen_share_bitrate_max_bps: 1_500_000,
        };

        handle.set_limits(Some(limits));

        assert!(matches!(handle.status(), CameraStatus::Error(_)));
        assert!(handle.session.peek().is_none());
        assert_eq!(handle.limits(), Some(limits));
        assert_eq!(*handle.generation.peek(), 1);
    });
}

#[test]
fn failed_start_that_releases_resources_leaves_starting_state() {
    struct FailedStart;
    impl CameraBackend for FailedStart {
        fn start(
            &self,
            _: CameraConfig,
            callbacks: CameraCallbacks,
        ) -> futures_util::future::LocalBoxFuture<'static, Result<Rc<dyn CameraSession>, CameraError>>
        {
            Box::pin(async move {
                callbacks.start_control.cancel();
                Err(CameraError::new("capture failed"))
            })
        }
    }
    use futures_util::FutureExt;
    let mut dom = VirtualDom::new(|| rsx! {});
    dom.rebuild_in_place();
    let handle = dom.in_scope(ScopeId::ROOT, || {
        let mut handle = CameraHandle::for_test();
        handle.backend = Rc::new(FailedStart);
        handle.start(Rc::new(|_| {}));
        handle
    });
    for _ in 0..4 {
        let _ = dom.wait_for_work().now_or_never();
        dom.render_immediate_to_vec();
    }
    assert!(matches!(&*handle.status.peek(), CameraStatus::Error(_)));
    assert!(handle.start_control.peek().is_none());
    assert!(handle.session.peek().is_none());
}

#[test]
fn stale_start_failure_does_not_replace_new_camera_session() {
    use futures_channel::oneshot;
    use futures_util::{FutureExt, future::LocalBoxFuture};
    use std::{
        cell::{Cell, RefCell},
        collections::VecDeque,
    };

    struct Session(Rc<Cell<bool>>);
    impl CameraSession for Session {
        fn set_bitrate_bps(&self, _: u32) -> Result<(), CameraError> {
            Ok(())
        }
        fn stop(&self) -> LocalBoxFuture<'static, Result<(), CameraError>> {
            self.0.set(true);
            futures_util::future::ready(Ok(())).boxed_local()
        }
    }
    type StartResult = Result<Rc<dyn CameraSession>, CameraError>;
    struct DelayedBackend(RefCell<VecDeque<oneshot::Receiver<StartResult>>>);
    impl CameraBackend for DelayedBackend {
        fn start(
            &self,
            _: CameraConfig,
            callbacks: CameraCallbacks,
        ) -> LocalBoxFuture<'static, StartResult> {
            let receiver = self.0.borrow_mut().pop_front().unwrap();
            async move {
                let result = receiver.await.unwrap();
                if result.is_err() {
                    callbacks.start_control.cancel();
                }
                result
            }
            .boxed_local()
        }
    }
    fn pump(dom: &mut VirtualDom) {
        for _ in 0..4 {
            let _ = dom.wait_for_work().now_or_never();
            dom.render_immediate_to_vec();
        }
    }
    let (first_tx, first_rx) = oneshot::channel();
    let (second_tx, second_rx) = oneshot::channel();
    let stopped = Rc::new(Cell::new(false));
    let mut dom = VirtualDom::new(|| rsx! {});
    dom.rebuild_in_place();
    let handle = dom.in_scope(ScopeId::ROOT, || {
        let mut handle = CameraHandle::for_test();
        handle.backend = Rc::new(DelayedBackend(RefCell::new(VecDeque::from([
            first_rx, second_rx,
        ]))));
        handle.start(Rc::new(|_| {}));
        handle
    });
    pump(&mut dom);
    assert_eq!(*handle.status.peek(), CameraStatus::Starting);

    dom.in_scope(ScopeId::ROOT, || {
        handle.stop();
        handle.start(Rc::new(|_| {}));
    });
    pump(&mut dom);
    assert!(
        first_tx
            .send(Err(CameraError::new("stale failure")))
            .is_ok()
    );
    pump(&mut dom);
    assert_eq!(*handle.status.peek(), CameraStatus::Starting);
    assert!(handle.start_control.peek().is_some());
    assert!(
        second_tx
            .send(Ok(Rc::new(Session(stopped.clone()))))
            .is_ok()
    );
    pump(&mut dom);

    assert_eq!(*handle.status.peek(), CameraStatus::Live);
    assert!(handle.start_control.peek().is_none());
    assert!(!stopped.get());
    dom.in_scope(ScopeId::ROOT, || handle.stop());
    assert!(stopped.get());
    assert_eq!(*handle.status.peek(), CameraStatus::Idle);
    assert!(handle.session.peek().is_none());
}

#[test]
fn cancelled_successful_start_is_not_published() {
    use futures_util::{FutureExt, future::LocalBoxFuture};
    use std::cell::Cell;

    struct Session(Rc<Cell<bool>>);
    impl CameraSession for Session {
        fn set_bitrate_bps(&self, _: u32) -> Result<(), CameraError> {
            Ok(())
        }
        fn stop(&self) -> LocalBoxFuture<'static, Result<(), CameraError>> {
            self.0.set(true);
            Box::pin(async { Ok(()) })
        }
    }
    struct CancelledStart(Rc<Cell<bool>>);
    impl CameraBackend for CancelledStart {
        fn start(
            &self,
            _: CameraConfig,
            callbacks: CameraCallbacks,
        ) -> LocalBoxFuture<'static, Result<Rc<dyn CameraSession>, CameraError>> {
            let stopped = self.0.clone();
            Box::pin(async move {
                callbacks.start_control.cancel();
                Ok(Rc::new(Session(stopped)) as Rc<dyn CameraSession>)
            })
        }
    }
    let stopped = Rc::new(Cell::new(false));
    let mut dom = VirtualDom::new(|| rsx! {});
    dom.rebuild_in_place();
    let handle = dom.in_scope(ScopeId::ROOT, || {
        let mut handle = CameraHandle::for_test();
        handle.backend = Rc::new(CancelledStart(stopped.clone()));
        handle.start(Rc::new(|_| {}));
        handle
    });
    for _ in 0..4 {
        let _ = dom.wait_for_work().now_or_never();
        dom.render_immediate_to_vec();
    }

    assert!(stopped.get());
    assert_eq!(*handle.status.peek(), CameraStatus::Idle);
    assert!(handle.session.peek().is_none());
    assert!(handle.start_control.peek().is_none());
}
