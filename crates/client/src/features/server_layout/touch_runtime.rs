//! Обновление сенсорной цели и прокрутки в рамках одного активного жеста.

use super::{auto_scroll::ScrollPointer, interaction::Interaction, touch::Phase, touch_targets};
use dioxus::{html::geometry::PixelsVector2D, prelude::*};
use futures_util::StreamExt;
use std::rc::Rc;

/// Последовательно применяет накопленные смещения, включая последнее перед отпусканием пальца.
/// Последнее смещение сохраняется после отпускания, но отмена или новый жест инвалидируют очередь.
pub(super) fn use_scroll(
    viewport: Signal<Option<Rc<MountedData>>>,
    scroll_epoch: Signal<u64>,
) -> Coroutine<(u64, f64)> {
    use_coroutine(
        move |mut deltas: futures_channel::mpsc::UnboundedReceiver<(u64, f64)>| async move {
            while let Some((mut epoch, mut delta)) = deltas.next().await {
                while let Ok((next_epoch, next)) = deltas.try_recv() {
                    if next_epoch == epoch {
                        delta += next;
                    } else {
                        epoch = next_epoch;
                        delta = next;
                    }
                }
                if *scroll_epoch.peek() != epoch {
                    continue;
                }
                let element = viewport.peek().clone();
                if let Some(element) = element {
                    let result = async {
                        let offset = element.get_scroll_offset().await?;
                        if *scroll_epoch.peek() != epoch {
                            debug!(epoch, "discarded superseded touch scroll");
                            return Ok(());
                        }
                        element
                            .scroll(
                                PixelsVector2D::new(offset.x, (offset.y + delta).max(0.0)),
                                ScrollBehavior::Instant,
                            )
                            .await
                    }
                    .await;
                    if let Err(error) = result {
                        debug!(%error, "server layout touch scroll unavailable");
                    }
                }
            }
        },
    )
}

pub(super) fn use_runtime(
    interaction: Interaction,
    viewport: Signal<Option<Rc<MountedData>>>,
    mut pointer: Signal<Option<ScrollPointer>>,
) {
    let touch = interaction.touch;
    let active = use_memo(move || (touch.gesture)().map(|gesture| (gesture.id, gesture.started)));
    use_resource(move || {
        let active = active();
        async move {
            let Some(active) = active else {
                return;
            };
            loop {
                let gesture = *touch.gesture.peek();
                let Some(gesture) =
                    gesture.filter(|gesture| (gesture.id, gesture.started) == active)
                else {
                    break;
                };
                let element = viewport.peek().clone();
                match gesture.phase {
                    Phase::Drag => {
                        pointer.set(Some(ScrollPointer::new(
                            gesture.point.1,
                            *interaction.drag_epoch.peek(),
                        )));
                        let target =
                            touch_targets::hit(touch, element, gesture.source, gesture.point).await;
                        if touch
                            .gesture
                            .peek()
                            .is_some_and(|current| current.matches_drag_sample(gesture))
                            && *interaction.dragged.peek() == Some(gesture.source)
                        {
                            if let Some(target) = target {
                                interaction.enter(target);
                            } else {
                                interaction.clear_hover();
                            }
                        } else {
                            debug!("discarded superseded server layout touch sample");
                        }
                    }
                    Phase::Press | Phase::Scroll => {}
                }
                crate::features::runtime::sleep_ms(32).await;
            }
        }
    });
}
