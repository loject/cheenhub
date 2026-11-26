//! Владение ресурсами WGC и освобождение обработчиков захвата.

use super::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession, warn};

pub(super) struct CaptureResources {
    pub(super) frame_pool: Direct3D11CaptureFramePool,
    pub(super) session: GraphicsCaptureSession,
    pub(super) item: GraphicsCaptureItem,
    pub(super) frame_token: i64,
    pub(super) closed_token: i64,
}

impl Drop for CaptureResources {
    fn drop(&mut self) {
        if let Err(error) = self.frame_pool.RemoveFrameArrived(self.frame_token) {
            warn!(%error, "не удалось снять обработчик WGC FrameArrived");
        }
        if let Err(error) = self.item.RemoveClosed(self.closed_token) {
            warn!(%error, "не удалось снять обработчик WGC Closed");
        }
        if let Err(error) = self.session.Close() {
            warn!(%error, "не удалось закрыть WGC capture session");
        }
        if let Err(error) = self.frame_pool.Close() {
            warn!(%error, "не удалось закрыть WGC frame pool");
        }
    }
}
