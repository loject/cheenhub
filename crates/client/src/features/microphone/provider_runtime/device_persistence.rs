//! Сохранение выбора устройства ввода.
use super::super::storage;
use dioxus::prelude::info;

/// Сохраняет непустой идентификатор устройства и его название либо сбрасывает выбор.
pub(in crate::features::microphone) fn persist_input_device(
    device_id: Option<&str>,
    label: Option<&str>,
) {
    match device_id {
        Some(device_id) if !device_id.is_empty() => {
            storage::save_input_device(device_id, label);
            info!(
                has_device = true,
                "persisted microphone input device preference"
            );
        }
        _ => {
            storage::clear_input_device_id();
            info!(
                has_device = false,
                "cleared microphone input device preference"
            );
        }
    }
}
