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
