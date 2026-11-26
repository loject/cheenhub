//! Компонент провайдера контекста камеры.

use std::rc::Rc;

use dioxus::prelude::*;

use crate::features::toast::ToastHandle;

use super::backend::{CameraSession, CameraStatus};
use super::native::default_backend;
use super::provider::CameraHandle;

/// Предоставляет состояние камеры аутентифицированным компонентам приложения.
#[component]
pub(crate) fn CameraProvider(children: Element) -> Element {
    let status = use_signal(|| CameraStatus::Idle);
    let session = use_signal(|| None::<Rc<dyn CameraSession>>);
    let generation = use_signal(|| 0);
    let start_control: Signal<Option<super::backend::CameraStartControl>> = use_signal(|| None);
    use_drop(move || {
        if let Some(control) = start_control.peek().clone() {
            control.cancel();
        }
        if let Some(active) = session.peek().clone() {
            drop(active.stop());
        }
    });
    let toast = use_context::<ToastHandle>();
    let backend = default_backend();
    let limits = use_signal(|| None::<cheenhub_contracts::ServerLimits>);
    let handle = CameraHandle {
        status,
        session,
        generation,
        start_control,
        provider_scope: dioxus::core::current_scope_id(),
        backend,
        toast,
        limits,
    };
    use_context_provider(move || handle.clone());

    rsx! {
        {children}
    }
}
