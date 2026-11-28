//! Автопрокрутка видимой области списка во время перетаскивания.

use super::interaction::MenuEntity;
use crate::features::runtime::sleep_ms;
use dioxus::{html::geometry::PixelsVector2D, prelude::*};
use std::rc::Rc;
use web_time::Instant;

const EDGE_PX: f64 = 36.0;
const MAX_STEP_PX: f64 = 14.0;
const INTERVAL_MS: u32 = 32;
const POINTER_TIMEOUT_MS: u128 = 600;

#[derive(Clone, Copy)]
pub(super) struct ScrollPointer {
    y: f64,
    updated: Instant,
    drag_epoch: u64,
}

impl ScrollPointer {
    /// Сохраняет координату указателя для конкретного поколения перетаскивания.
    pub(super) fn new(y: f64, drag_epoch: u64) -> Self {
        Self {
            y,
            updated: Instant::now(),
            drag_epoch,
        }
    }

    fn is_current(self, drag_epoch: u64, now: Instant) -> bool {
        self.drag_epoch == drag_epoch
            && now.saturating_duration_since(self.updated).as_millis() <= POINTER_TIMEOUT_MS
    }

    fn matches_sample(self, measured: Self, drag_epoch: u64, now: Instant) -> bool {
        self.is_current(drag_epoch, now)
            && measured.drag_epoch == drag_epoch
            && self.y == measured.y
    }
}

fn scroll_step(y: f64, top: f64, height: f64) -> f64 {
    if height <= 0.0 || y < top || y > top + height {
        return 0.0;
    }
    let edge = EDGE_PX.min(height / 2.0);
    let from_top = y - top;
    let from_bottom = height - from_top;
    if from_top < edge {
        -MAX_STEP_PX * (1.0 - from_top / edge)
    } else if from_bottom < edge {
        MAX_STEP_PX * (1.0 - from_bottom / edge)
    } else {
        0.0
    }
}

/// Прокручивает список только при активном жесте и свежих координатах указателя.
/// Использует MountedData, не обращаясь напрямую к DOM или нативным окнам.
pub(super) fn use_auto_scroll(
    dragged: Signal<Option<MenuEntity>>,
    drag_epoch: Signal<u64>,
    viewport: Signal<Option<Rc<MountedData>>>,
    pointer: Signal<Option<ScrollPointer>>,
) {
    use_resource(move || {
        let source = dragged();
        let epoch = drag_epoch();
        let element = viewport();
        async move {
            let (Some(source), Some(element)) = (source, element) else {
                return;
            };
            while *dragged.peek() == Some(source) && *drag_epoch.peek() == epoch {
                let sample = *pointer.peek();
                if let Some(sample) =
                    sample.filter(|sample| sample.is_current(epoch, Instant::now()))
                {
                    let result = async {
                        let rect = element.get_client_rect().await?;
                        let step = scroll_step(sample.y, rect.origin.y, rect.size.height);
                        if step == 0.0 {
                            return Ok::<_, dioxus::html::MountedError>(());
                        }
                        let offset = element.get_scroll_offset().await?;
                        let size = element.get_scroll_size().await?;
                        let max = (size.height - rect.size.height).max(0.0);
                        let next = (offset.y + step).clamp(0.0, max);
                        if (next - offset.y).abs() > 0.1 {
                            if *dragged.peek() != Some(source)
                                || *drag_epoch.peek() != epoch
                                || !pointer
                                    .peek()
                                    .is_some_and(|current| current.matches_sample(sample, epoch, Instant::now()))
                            {
                                debug!(
                                    epoch,
                                    "discarded autoscroll after server layout pointer changed or drag ended"
                                );
                                return Ok(());
                            }
                            element
                                .scroll(
                                    PixelsVector2D::new(offset.x, next),
                                    ScrollBehavior::Instant,
                                )
                                .await?;
                        }
                        Ok(())
                    }
                    .await;
                    if let Err(error) = result {
                        debug!(%error,"server layout autoscroll unavailable");
                        break;
                    }
                }
                sleep_ms(INTERVAL_MS).await;
            }
        }
    });
}

#[cfg(test)]
mod tests;
