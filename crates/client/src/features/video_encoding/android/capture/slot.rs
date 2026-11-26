//! Резервирование Android-ресурсов камеры и демонстрации экрана.

use futures_util::lock::{Mutex, OwnedMutexGuard};
use std::sync::{Arc, OnceLock};

static CAMERA: OnceLock<Arc<Mutex<bool>>> = OnceLock::new();
static SCREEN: OnceLock<Arc<Mutex<bool>>> = OnceLock::new();

/// Исключительное владение ресурсами одного типа захвата до завершения очистки.
pub(crate) struct CaptureLease(OwnedMutexGuard<bool>);

impl CaptureLease {
    /// Запрещает повторный захват после неподтверждённой остановки ресурсов.
    pub(super) fn invalidate(&mut self) {
        *self.0 = true;
    }
}

async fn reserve(slot: Arc<Mutex<bool>>) -> Result<CaptureLease, String> {
    let guard = slot.lock_owned().await;
    if *guard {
        return Err("Не удалось освободить предыдущий захват. Перезапустите приложение.".into());
    }
    Ok(CaptureLease(guard))
}

/// Ожидает освобождения предыдущей камеры, не блокируя UI.
pub(super) async fn reserve_camera() -> Result<CaptureLease, String> {
    reserve(CAMERA.get_or_init(Default::default).clone()).await
}

/// Ожидает освобождения предыдущей демонстрации, независимо от камеры.
pub(super) async fn reserve_screen_share() -> Result<CaptureLease, String> {
    reserve(SCREEN.get_or_init(Default::default).clone()).await
}

#[cfg(test)]
mod tests;
