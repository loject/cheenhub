//! Владелец окна выбора источника демонстрации экрана.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dioxus::prelude::*;

use super::provider::ScreenShareHandle;
use super::source_picker::{
    ScreenShareSelection, ScreenShareSource, ScreenShareSourcePicker, ScreenShareSourcePickerState,
};
use super::source_preview::{self, MonitorPreview};
use crate::features::limits::effective_screen_share_limit_mbps;

/// Загружает превью и обслуживает результат окна выбора.
#[component]
pub(super) fn ScreenSharePickerHost() -> Element {
    let screen_share = use_context::<ScreenShareHandle>();
    let screen_share_for_close = screen_share.clone();
    let mut previews = use_resource(source_preview::load_previews);
    let picker_state = if screen_share.supports_platform_quality_picker() {
        ScreenShareSourcePickerState::Browser
    } else {
        match previews.state().cloned() {
            UseResourceState::Pending => ScreenShareSourcePickerState::Loading,
            UseResourceState::Ready | UseResourceState::Stopped | UseResourceState::Paused => {
                match previews.read().clone() {
                    None => ScreenShareSourcePickerState::Loading,
                    Some(Ok(previews)) => ScreenShareSourcePickerState::Ready(
                        previews.into_iter().map(source_from_preview).collect(),
                    ),
                    Some(Err(error)) => ScreenShareSourcePickerState::Error(error.to_string()),
                }
            }
        }
    };
    let max_bitrate_mbps = effective_screen_share_limit_mbps((screen_share.limits)());

    rsx! {
        ScreenShareSourcePicker {
            state: picker_state,
            initial_selection: (screen_share.last_selection)(),
            max_bitrate_mbps,
            on_close: move |_| screen_share_for_close.cancel_picker(),
            on_retry: move |_| {
                info!("retrying screen share source preview loading");
                previews.clear();
                previews.restart();
            },
            on_confirm: move |selection: ScreenShareSelection| {
                info!(
                    source_id = ?selection.source_id,
                    resolution = ?selection.resolution,
                    frame_rate = ?selection.frame_rate,
                    "screen share source selection accepted"
                );
                screen_share.start_selected(selection);
            },
        }
    }
}

fn source_from_preview(preview: MonitorPreview) -> ScreenShareSource {
    ScreenShareSource {
        id: preview.id,
        name: preview.display_name,
        width: preview.width,
        height: preview.height,
        preview_url: format!(
            "data:image/png;base64,{}",
            STANDARD.encode(preview.png_bytes)
        ),
        is_primary: preview.primary,
    }
}

#[cfg(test)]
mod tests;
