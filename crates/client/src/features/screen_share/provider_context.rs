//! Компонент провайдера контекста демонстрации экрана.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::current_scope_id;
use dioxus::prelude::*;

use crate::features::toast::ToastHandle;

use super::backend::{ScreenShareSession, ScreenShareStatus};
use super::native::default_backend;
use super::picker_host::ScreenSharePickerHost;
use super::provider::ScreenShareHandle;

#[cfg(test)]
mod tests;

/// Предоставляет состояние захвата экрана аутентифицированным компонентам приложения.
#[component]
pub(crate) fn ScreenShareProvider(children: Element) -> Element {
    let status = use_signal(|| ScreenShareStatus::Idle);
    let session = use_signal(|| None::<Rc<dyn ScreenShareSession>>);
    let generation = use_signal(|| 0);
    let audio_state = use_signal(super::backend::ScreenShareAudioState::default);
    let picker_open = use_signal(|| false);
    let last_selection = use_signal(|| None);
    let toast = use_context::<ToastHandle>();
    let backend = default_backend();
    let start_control = use_signal(|| None);
    register_pending_start_cleanup(start_control);
    use_drop(move || {
        if let Some(active) = session.peek().clone() {
            drop(active.stop());
        }
    });
    let limits = use_signal(|| None::<cheenhub_contracts::ServerLimits>);
    let handle = ScreenShareHandle {
        audio_state,
        provider_scope: current_scope_id(),
        status,
        session,
        generation,
        start_control,
        backend,
        toast,
        picker_open,
        last_selection,
        pending_on_frame: Rc::new(RefCell::new(None)),
        limits,
        requested_bitrate: use_signal(|| None),
    };
    use_context_provider(move || handle.clone());

    rsx! {
        {children}
        if picker_open() {
            ScreenSharePickerHost {}
        }
    }
}

fn register_pending_start_cleanup(
    start_control: Signal<Option<super::backend::ScreenShareStartControl>>,
) {
    use_drop(move || {
        if let Some(control) = start_control.peek().clone() {
            info!("screen share provider dropped during startup; cancelling pending capture");
            control.cancel();
        }
    });
}
