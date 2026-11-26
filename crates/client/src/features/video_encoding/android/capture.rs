//! Android bridge захвата камеры и экрана.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use futures_util::{
    FutureExt,
    future::{LocalBoxFuture, Shared},
};

mod slot;
use slot::CaptureLease;

const STOP_ACK_TIMEOUT: Duration = Duration::from_secs(5);
use jni::JNIEnv;
use jni::objects::{GlobalRef, JObject, JString, JValue};

use crate::features::runtime::android::{
    AndroidPermission, ForegroundServiceKind, PermissionResult, android_bridge, guard_jni_result,
    take_media_projection_grant,
};

use super::encoder::{AndroidEncoderSurface, AndroidSurfaceVideoEncoder};

/// Активный Android-источник кадров, подключенный к encoder Surface.
pub(crate) trait AndroidVideoCaptureSession {
    /// Немедленно отзывает захват, затем освобождает encoder после подтверждения JNI.
    /// Очистка продолжается даже при уничтожении возвращённого future.
    fn stop(&self) -> LocalBoxFuture<'static, Result<(), String>>;
}

/// Адаптер Activity для Camera2 и MediaProjection.
pub(crate) trait AndroidVideoCaptureBridge {
    /// Запрашивает разрешение до выделения ресурсов кодировщика.
    fn request_camera_permission(&self) -> LocalBoxFuture<'static, Result<(), String>>;
    /// Получает одноразовый MediaProjection consent без запуска захвата.
    fn request_screen_share_permission(&self)
    -> LocalBoxFuture<'static, Result<GlobalRef, String>>;

    /// Резервирует ресурсы камеры до выделения encoder и завершения очистки.
    fn reserve_camera(&self) -> LocalBoxFuture<'static, Result<CaptureLease, String>>;
    /// Резервирует ресурсы демонстрации до выделения encoder и завершения очистки.
    fn reserve_screen_share(&self) -> LocalBoxFuture<'static, Result<CaptureLease, String>>;

    /// Направляет камеру в encoder Surface после получения разрешения вызывающим кодом.
    ///
    /// Передаёт созданный ресурс в `on_pending` до ожидания запуска JNI.
    fn start_camera(
        &self,
        lease: CaptureLease,
        encoder: Rc<AndroidSurfaceVideoEncoder>,
        width: u32,
        height: u32,
        frame_rate: u32,
        on_ended: Rc<dyn Fn()>,
        on_pending: Box<dyn FnOnce(Rc<dyn AndroidVideoCaptureSession>)>,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn AndroidVideoCaptureSession>, String>>;
    /// Создаёт VirtualDisplay после получения MediaProjection consent.
    ///
    /// Передаёт созданный ресурс в `on_pending` до ожидания запуска JNI.
    fn start_screen_share(
        &self,
        lease: CaptureLease,
        intent: GlobalRef,
        encoder: Rc<AndroidSurfaceVideoEncoder>,
        width: u32,
        height: u32,
        frame_rate: u32,
        on_ended: Rc<dyn Fn()>,
        on_pending: Box<dyn FnOnce(Rc<dyn AndroidVideoCaptureSession>)>,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn AndroidVideoCaptureSession>, String>>;
}

thread_local! {
    static ENDED_RELAY_STARTED: Cell<bool> = const { Cell::new(false) };
    static CAPTURE_ENDED_CALLBACKS: RefCell<HashMap<i32, Rc<dyn Fn()>>> = RefCell::new(HashMap::new());
}
static NEXT_CAPTURE_ID: AtomicI32 = AtomicI32::new(1);
static CAMERA_START_RESULTS: OnceLock<
    Mutex<HashMap<i32, futures_channel::oneshot::Sender<Result<(), String>>>>,
> = OnceLock::new();
static ENDED_EVENTS: OnceLock<Mutex<Vec<i32>>> = OnceLock::new();

/// Устанавливает Activity-адаптер до создания media provider'ов.
/// Возвращает установленный Activity-адаптер.
pub(crate) fn android_video_capture_bridge() -> Result<Rc<dyn AndroidVideoCaptureBridge>, String> {
    ensure_ended_event_relay();
    Ok(Rc::new(JniAndroidVideoCaptureBridge))
}

struct JniAndroidVideoCaptureBridge;
struct JniAndroidVideoCaptureSession {
    id: i32,
    service: ForegroundServiceKind,
    encoder: Rc<AndroidSurfaceVideoEncoder>,
    stopped: Cell<bool>,
    lease: RefCell<Option<CaptureLease>>,
    cleanup: RefCell<Option<Shared<LocalBoxFuture<'static, Result<(), String>>>>>,
}

impl AndroidVideoCaptureSession for JniAndroidVideoCaptureSession {
    fn stop(&self) -> LocalBoxFuture<'static, Result<(), String>> {
        if let Some(cleanup) = self.cleanup.borrow().as_ref() {
            return cleanup.clone().boxed_local();
        }
        self.stopped.set(true);
        let lease = self
            .lease
            .borrow_mut()
            .take()
            .expect("capture owns its reservation");
        CAPTURE_ENDED_CALLBACKS.with(|callbacks| callbacks.borrow_mut().remove(&self.id));
        complete_camera_start(self.id, Err("Запуск Android-захвата отменён.".into()));
        let id = self.id;
        let service = self.service;
        let encoder = self.encoder.clone();
        let (sender, receiver) = futures_channel::oneshot::channel();
        wry::prelude::dispatch(move |env, activity, _| {
            let result =
                env.call_method(activity, "stopCheenHubCapture", "(I)V", &[JValue::Int(id)]);
            let result = guard_jni_result(env, "stopCheenHubCapture", result)
                .map(|_| ())
                .map_err(|error| error.to_string());
            let _ = sender.send(result);
        });
        let (finished, completion) = futures_channel::oneshot::channel();
        let cleanup = async move {
            completion
                .await
                .map_err(|_| "Очистка Android-захвата прервана.".to_owned())?
        }
        .boxed_local()
        .shared();
        self.cleanup.replace(Some(cleanup.clone()));
        // Резервация и encoder принадлежат очистке до завершения JNI независимо от UI.
        dioxus::core::Runtime::current().in_scope(dioxus::prelude::ScopeId::ROOT, || {
            dioxus::prelude::spawn(async move {
                let mut lease = lease;
                let capture = match tokio::time::timeout(STOP_ACK_TIMEOUT, receiver).await {
                    Ok(Ok(result)) => result,
                    Ok(Err(_)) => Err("Подтверждение остановки Android-захвата потеряно.".into()),
                    Err(_) => Err("Android не подтвердил остановку захвата за 5 секунд.".into()),
                };
                let codec = super::super::backend::VideoFrameEncoder::close(encoder.as_ref()).map_err(|error| error.to_string());
                if capture.is_err() || codec.is_err() {
                    lease.invalidate();
                    dioxus::prelude::warn!(capture_id = id, "blocked Android capture restart after unconfirmed resource release");
                }
                drop(encoder);
                let foreground = android_bridge().map_err(|error| error.to_string()).and_then(|bridge| bridge.stop_foreground_service(service).map_err(|error| error.to_string()));
                let result = capture.and(codec).and(foreground);
                drop(lease);
                match &result {
                    Ok(()) => dioxus::prelude::debug!(capture_id = id, "Android capture and encoder released"),
                    Err(error) => dioxus::prelude::warn!(capture_id = id, %error, "failed to release Android capture"),
                }
                let _ = finished.send(result);
            });
        });
        cleanup.boxed_local()
    }
}

impl AndroidVideoCaptureBridge for JniAndroidVideoCaptureBridge {
    fn reserve_camera(&self) -> LocalBoxFuture<'static, Result<CaptureLease, String>> {
        Box::pin(slot::reserve_camera())
    }

    fn reserve_screen_share(&self) -> LocalBoxFuture<'static, Result<CaptureLease, String>> {
        Box::pin(slot::reserve_screen_share())
    }

    fn request_camera_permission(&self) -> LocalBoxFuture<'static, Result<(), String>> {
        Box::pin(request_camera_permission())
    }

    fn request_screen_share_permission(
        &self,
    ) -> LocalBoxFuture<'static, Result<GlobalRef, String>> {
        Box::pin(request_screen_share_permission())
    }

    fn start_camera(
        &self,
        lease: CaptureLease,
        encoder: Rc<AndroidSurfaceVideoEncoder>,
        width: u32,
        height: u32,
        frame_rate: u32,
        on_ended: Rc<dyn Fn()>,
        on_pending: Box<dyn FnOnce(Rc<dyn AndroidVideoCaptureSession>)>,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn AndroidVideoCaptureSession>, String>> {
        Box::pin(async move {
            let platform = android_bridge().map_err(|e| e.to_string())?;
            platform
                .start_foreground_service(ForegroundServiceKind::Camera)
                .map_err(|e| e.to_string())?;
            let id = next_capture_id();
            let session = Rc::new(JniAndroidVideoCaptureSession {
                id,
                service: ForegroundServiceKind::Camera,
                encoder: encoder.clone(),
                stopped: Cell::new(false),
                lease: RefCell::new(Some(lease)),
                cleanup: RefCell::new(None),
            });
            let ended_session = session.clone();
            let ended = Rc::new(move || {
                drop(ended_session.stop());
                on_ended();
            });
            CAPTURE_ENDED_CALLBACKS.with(|callbacks| callbacks.borrow_mut().insert(id, ended));
            on_pending(session.clone());
            if session.stopped.get() {
                return Err("Запуск Android-захвата отменён.".into());
            }
            if let Err(error) =
                dispatch_camera_start(id, encoder.input_surface(), width, height, frame_rate).await
            {
                if let Err(cleanup_error) = session.stop().await {
                    dioxus::prelude::warn!(capture_id = id, %cleanup_error, "failed to release Android capture after startup failure");
                }
                return Err(error);
            }
            Ok(session as Rc<dyn AndroidVideoCaptureSession>)
        })
    }

    fn start_screen_share(
        &self,
        lease: CaptureLease,
        intent: GlobalRef,
        encoder: Rc<AndroidSurfaceVideoEncoder>,
        width: u32,
        height: u32,
        _frame_rate: u32,
        on_ended: Rc<dyn Fn()>,
        on_pending: Box<dyn FnOnce(Rc<dyn AndroidVideoCaptureSession>)>,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn AndroidVideoCaptureSession>, String>> {
        Box::pin(async move {
            let platform = android_bridge().map_err(|e| e.to_string())?;
            platform
                .start_foreground_service(ForegroundServiceKind::MediaProjection)
                .map_err(|e| e.to_string())?;
            let id = next_capture_id();
            let session = Rc::new(JniAndroidVideoCaptureSession {
                id,
                service: ForegroundServiceKind::MediaProjection,
                encoder: encoder.clone(),
                stopped: Cell::new(false),
                lease: RefCell::new(Some(lease)),
                cleanup: RefCell::new(None),
            });
            let ended_session = session.clone();
            let ended = Rc::new(move || {
                drop(ended_session.stop());
                on_ended();
            });
            CAPTURE_ENDED_CALLBACKS.with(|callbacks| callbacks.borrow_mut().insert(id, ended));
            on_pending(session.clone());
            if session.stopped.get() {
                return Err("Запуск Android-захвата отменён.".into());
            }
            if let Err(error) =
                dispatch_screen_start(id, intent, encoder.input_surface(), width, height).await
            {
                if let Err(cleanup_error) = session.stop().await {
                    dioxus::prelude::warn!(capture_id = id, %cleanup_error, "failed to release Android capture after startup failure");
                }
                return Err(error);
            }
            Ok(session as Rc<dyn AndroidVideoCaptureSession>)
        })
    }
}

async fn request_screen_share_permission() -> Result<GlobalRef, String> {
    let (sender, receiver) = futures_channel::oneshot::channel();
    android_bridge()
        .map_err(|e| e.to_string())?
        .request_media_projection(Box::new(move |result| {
            let _ = sender.send(result);
        }))
        .map_err(|e| e.to_string())?;
    let grant = receiver
        .await
        .map_err(|_| "MediaProjection consent callback потерян".to_owned())?
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Пользователь отменил демонстрацию экрана".to_owned())?;
    take_media_projection_grant(grant).map_err(|e| e.to_string())
}

async fn request_camera_permission() -> Result<(), String> {
    let (sender, receiver) = futures_channel::oneshot::channel();
    android_bridge()
        .map_err(|e| e.to_string())?
        .request_permission(
            AndroidPermission::Camera,
            Box::new(move |result| {
                let _ = sender.send(result);
            }),
        )
        .map_err(|e| e.to_string())?;
    match receiver
        .await
        .map_err(|_| "Android camera permission callback потерян".to_owned())?
        .map_err(|e| e.to_string())?
    {
        PermissionResult::Granted => Ok(()),
        PermissionResult::Denied => Err("Доступ к камере отклонён".into()),
        PermissionResult::DeniedPermanently => {
            Err("Доступ к камере запрещён в настройках Android".into())
        }
    }
}

async fn dispatch_camera_start(
    id: i32,
    surface: AndroidEncoderSurface,
    width: u32,
    height: u32,
    fps: u32,
) -> Result<(), String> {
    let (started_sender, started_receiver) = futures_channel::oneshot::channel();
    CAMERA_START_RESULTS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "Не удалось зарегистрировать запуск Camera2.".to_owned())?
        .insert(id, started_sender);
    let (sender, receiver) = futures_channel::oneshot::channel();
    wry::prelude::dispatch(move |env, activity, _| {
        let call = env.call_method(
            activity,
            "startCheenHubCamera",
            "(ILandroid/view/Surface;III)V",
            &[
                JValue::Int(id),
                JValue::Object(surface.as_obj()),
                JValue::Int(width as i32),
                JValue::Int(height as i32),
                JValue::Int(fps as i32),
            ],
        );
        let result = guard_jni_result(env, "startCheenHubCamera", call)
            .map(|_| ())
            .map_err(|e| e.to_string());
        let _ = sender.send(result);
    });
    receiver
        .await
        .map_err(|_| "Android Camera2 dispatch callback потерян".to_owned())??;
    started_receiver
        .await
        .map_err(|_| "Android Camera2 start callback потерян".to_owned())?
}

fn complete_camera_start(id: i32, result: Result<(), String>) {
    let sender = CAMERA_START_RESULTS
        .get_or_init(Default::default)
        .lock()
        .ok()
        .and_then(|mut pending| pending.remove(&id));
    if let Some(sender) = sender {
        let _ = sender.send(result);
    }
}

/// JNI callback готовности Camera2; поздний ответ отменённого запуска игнорируется.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_dioxus_main_MainActivity_nativeOnCheenHubCameraStarted(
    mut env: JNIEnv<'_>,
    _activity: JObject<'_>,
    capture_id: jni::sys::jint,
    error: JString<'_>,
) {
    let result = if error.is_null() {
        Ok(())
    } else {
        Err(env
            .get_string(&error)
            .map(|value| value.into())
            .unwrap_or_else(|_| "Не удалось запустить Camera2.".to_owned()))
    };
    complete_camera_start(capture_id, result);
}

async fn dispatch_screen_start(
    id: i32,
    intent: GlobalRef,
    surface: AndroidEncoderSurface,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let (sender, receiver) = futures_channel::oneshot::channel();
    wry::prelude::dispatch(move |env, activity, _| {
        let call = env.call_method(
            activity,
            "startCheenHubScreenShare",
            "(ILandroid/content/Intent;Landroid/view/Surface;II)V",
            &[
                JValue::Int(id),
                JValue::Object(intent.as_obj()),
                JValue::Object(surface.as_obj()),
                JValue::Int(width as i32),
                JValue::Int(height as i32),
            ],
        );
        let result = guard_jni_result(env, "startCheenHubScreenShare", call)
            .map(|_| ())
            .map_err(|e| e.to_string());
        let _ = sender.send(result);
    });
    receiver
        .await
        .map_err(|_| "Android MediaProjection start callback потерян".to_owned())?
}

fn next_capture_id() -> i32 {
    NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed)
}

struct EndedRelayLifetime;

impl Drop for EndedRelayLifetime {
    fn drop(&mut self) {
        ENDED_RELAY_STARTED.with(|started| started.set(false));
    }
}

fn ensure_ended_event_relay() {
    if ENDED_RELAY_STARTED.with(|started| started.replace(true)) {
        return;
    }
    let lifetime = EndedRelayLifetime;
    dioxus::core::Runtime::current().in_scope(dioxus::prelude::ScopeId::ROOT, || {
        dioxus::prelude::spawn(async move {
            let _lifetime = lifetime;
            dioxus::prelude::debug!("Android capture event relay started on root scope");
            loop {
                let ids = ENDED_EVENTS
                    .get_or_init(|| Mutex::new(Vec::new()))
                    .lock()
                    .map(|mut events| std::mem::take(&mut *events))
                    .unwrap_or_default();
                for id in ids {
                    if let Some(callback) =
                        CAPTURE_ENDED_CALLBACKS.with(|callbacks| callbacks.borrow_mut().remove(&id))
                    {
                        callback();
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
    });
}

/// JNI callback системного завершения Camera2 или MediaProjection capture.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_dioxus_main_MainActivity_nativeOnCheenHubCaptureEnded(
    _env: JNIEnv<'_>,
    _activity: JObject<'_>,
    capture_id: jni::sys::jint,
) {
    if let Ok(mut events) = ENDED_EVENTS.get_or_init(|| Mutex::new(Vec::new())).lock() {
        events.push(capture_id);
    }
}
