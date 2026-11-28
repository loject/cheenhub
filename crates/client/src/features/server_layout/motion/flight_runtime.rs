//! Измерение движущейся конечной точки только на время перелёта аватара.

use super::{Motion, RowKey, Touch, VisualRect};
use dioxus::prelude::*;
use std::rc::Rc;

pub(super) async fn retarget(
    mut motion: Motion,
    touch: Touch,
    element: &Rc<MountedData>,
    batch: u64,
) {
    let Ok(view) = element.get_client_rect().await else {
        return;
    };
    let Ok(offset) = element.get_scroll_offset().await else {
        return;
    };
    let folders = touch.open_folders.peek().clone();
    let rows = motion.anchors.peek().clone();
    let previews = motion.previews.peek().clone();
    let active = motion.flights.peek().clone();
    let updates = futures_util::future::join_all(
        active
            .into_iter()
            .filter(|(_, flight)| flight.batch == batch)
            .map(|(key, _)| {
                let row = rows.get(&key);
                let parent = row.map_or_else(
                    || previews.get(&key).and_then(|row| row.parent),
                    |row| row.parent,
                );
                let hidden = parent.is_some_and(|id| !folders.contains(&id));
                let (anchor, fallback) = if hidden {
                    match previews.get(&key) {
                        Some(anchor) => (Some(anchor.clone()), false),
                        None => (
                            parent.and_then(|id| rows.get(&RowKey::Folder(id))).cloned(),
                            true,
                        ),
                    }
                } else {
                    (row.cloned(), false)
                };
                async move {
                    let rect = anchor?.layout.get_client_rect().await.ok()?;
                    let x = rect.origin.x - view.origin.x + offset.x;
                    let y = rect.origin.y - view.origin.y + offset.y;
                    let rect = if fallback {
                        VisualRect {
                            x: x + 18.0,
                            y: y + 18.0,
                            w: 12.0,
                            h: 12.0,
                        }
                    } else {
                        VisualRect {
                            x,
                            y,
                            w: rect.size.width,
                            h: rect.size.height.min(48.0),
                        }
                    };
                    (rect.w > 0.0 && rect.h > 0.0).then_some((key, rect))
                }
            }),
    )
    .await;
    let Ok(final_offset) = element.get_scroll_offset().await else {
        return;
    };
    if (final_offset.y - offset.y).abs() > 0.1 {
        return;
    }
    let now = web_time::Instant::now();
    let mut next = motion.flights.peek().clone();
    let mut changed = false;
    for (key, to) in updates.into_iter().flatten() {
        if let Some(flight) = next.get_mut(&key).filter(|flight| flight.batch == batch) {
            changed |= flight.retarget(to, now);
        }
    }
    if changed {
        debug!(
            batch,
            "retargeted server layout flight from current visual position"
        );
        motion.flights.set(next);
    }
}
