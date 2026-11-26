//! Проверки гонок битрейта с асинхронным запуском захвата.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_channel::{mpsc, oneshot};
use futures_util::future::{FutureExt, LocalBoxFuture, pending, ready};

use super::{MicrophoneRuntime, run_microphone_runtime};
use crate::features::microphone::backend::{
    MicrophoneBackend, MicrophoneCallbacks, MicrophoneConfig, MicrophoneError, MicrophoneSession,
    MicrophoneStatus,
};
use crate::features::microphone::provider::{MicrophoneCommand, MicrophoneHandle};
use crate::features::toast::ToastHandle;

struct RecordingSession(Rc<Cell<u32>>);

impl MicrophoneSession for RecordingSession {
    fn stop_immediately(&self) {}

    fn stop(&self) -> LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        ready(Ok(())).boxed_local()
    }

    fn set_bitrate_bps(
        &self,
        bitrate_bps: u32,
    ) -> LocalBoxFuture<'static, Result<(), MicrophoneError>> {
        self.0.set(bitrate_bps);
        ready(Ok(())).boxed_local()
    }

    fn set_input_gain(&self, _: f32) -> Result<(), MicrophoneError> {
        Ok(())
    }
}

struct DelayedBackend {
    permit: RefCell<Option<oneshot::Receiver<()>>>,
    bitrate_bps: Rc<Cell<u32>>,
}

impl MicrophoneBackend for DelayedBackend {
    fn start(
        &self,
        config: MicrophoneConfig,
        _: MicrophoneCallbacks,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn MicrophoneSession>, MicrophoneError>> {
        self.bitrate_bps.set(config.bitrate_bps);
        let permit = self.permit.borrow_mut().take().unwrap();
        let session: Rc<dyn MicrophoneSession> =
            Rc::new(RecordingSession(self.bitrate_bps.clone()));
        async move {
            permit.await.unwrap();
            Ok(session)
        }
        .boxed_local()
    }
}

#[test]
fn bitrate_changed_during_start_reaches_the_new_session() {
    check_bitrate_changed_during_start(false);
}

#[test]
fn bitrate_changed_during_restart_reaches_the_replacement_session() {
    check_bitrate_changed_during_start(true);
}

fn check_bitrate_changed_during_start(restart: bool) {
    let bitrate_bps = Rc::new(Cell::new(0));
    let (allow_start, permit) = oneshot::channel();
    let mut dom = VirtualDom::new(|| rsx! {});
    dom.rebuild_in_place();
    let microphone = dom.in_scope(ScopeId::ROOT, || {
        let mut handle = MicrophoneHandle::for_test();
        let (commands, receiver) = mpsc::unbounded::<MicrophoneCommand>();
        handle.commands = commands;
        let previous_session = restart.then(|| {
            let session: Rc<dyn MicrophoneSession> =
                Rc::new(RecordingSession(Rc::new(Cell::new(0))));
            session
        });
        let runtime = MicrophoneRuntime {
            backend: Rc::new(DelayedBackend {
                permit: RefCell::new(Some(permit)),
                bitrate_bps: bitrate_bps.clone(),
            }),
            session: Signal::new(previous_session),
            status: handle.status,
            level: handle.level,
            level_active: handle.level_active,
            generation: handle.generation,
            start_control: handle.start_control,
            selected_input_device_id: handle.selected_input_device_id,
            input_volume_percent: handle.input_volume_percent,
            recording_generation: handle.recording_generation.clone(),
            push_to_talk_key: handle.push_to_talk_key,
            activation_mode: handle.activation_mode,
            activation_runtime: handle.activation_runtime.clone(),
            vad_threshold_percent: handle.vad_threshold_percent,
            neural_vad_threshold_percent: handle.neural_vad_threshold_percent,
            denoise_mode: handle.denoise_mode,
            denoise_pending: handle.denoise_pending,
            denoise_failed: handle.denoise_failed,
            denoise_timeout: || pending().boxed_local(),
            denoise_cancel: Rc::new(RefCell::new(None)),
            denoise_runtime: handle.denoise_runtime.clone(),
            active_capture: handle.active_capture,
            active_on_frame: handle.active_on_frame,
            active_uplink: handle.active_uplink,
            target_bitrate_bps: handle.target_bitrate_bps,
            toast: ToastHandle::for_test(),
        };
        spawn(run_microphone_runtime(receiver, runtime));
        handle.set_bitrate_bps(48_000);
        if restart {
            handle.restart(Rc::new(|_| {}));
        } else {
            handle.start(Rc::new(|_| {}));
        }
        handle
    });
    pump(&mut dom);
    assert_eq!(*microphone.status.peek(), MicrophoneStatus::Starting);
    assert_eq!(bitrate_bps.get(), 48_000);

    dom.in_scope(ScopeId::ROOT, || microphone.set_bitrate_bps(32_000));
    pump(&mut dom);
    allow_start.send(()).unwrap();
    pump(&mut dom);

    assert_eq!(*microphone.status.peek(), MicrophoneStatus::Live);
    assert_eq!(bitrate_bps.get(), 32_000);
}

fn pump(dom: &mut VirtualDom) {
    let _ = dom.wait_for_work().now_or_never();
    dom.render_immediate_to_vec();
}
