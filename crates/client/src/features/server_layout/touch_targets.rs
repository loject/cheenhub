//! Преобразование координат сенсорного жеста в общие цели перемещения.

use super::{
    interaction::{DropTarget, MenuEntity},
    touch::Touch,
};
use cheenhub_contracts::server_layout::{FolderPosition, MovePosition};
use dioxus::prelude::*;
use std::{collections::HashMap, rc::Rc};
use uuid::Uuid;
use web_time::Instant;

fn target(
    source: MenuEntity,
    entity: MenuEntity,
    parent: Option<Uuid>,
    fraction: f64,
) -> Option<DropTarget> {
    if source == entity {
        return None;
    }
    let position = match (source, entity, parent) {
        (MenuEntity::Folder(_), _, Some(_)) => return None,
        (_, MenuEntity::Server(server), Some(folder_id)) => MovePosition::IntoFolder {
            folder_id,
            position: if fraction < 0.5 {
                FolderPosition::Before(server)
            } else {
                FolderPosition::After(server)
            },
        },
        (MenuEntity::Server(_), MenuEntity::Server(server), None)
            if (0.25..0.75).contains(&fraction) =>
        {
            return Some(DropTarget::Group(server));
        }
        (_, MenuEntity::Server(server), None) => {
            if fraction < 0.5 {
                MovePosition::Before(server)
            } else {
                MovePosition::After(server)
            }
        }
        (MenuEntity::Server(_), MenuEntity::Folder(folder_id), None)
            if (0.25..0.75).contains(&fraction) =>
        {
            MovePosition::IntoFolder {
                folder_id,
                position: FolderPosition::Last,
            }
        }
        (_, MenuEntity::Folder(folder_id), None) => {
            if fraction < 0.5 {
                MovePosition::BeforeFolder(folder_id)
            } else {
                MovePosition::AfterFolder(folder_id)
            }
        }
        _ => return None,
    };
    Some(DropTarget::Move(position))
}

#[derive(Clone, Copy, Debug)]
struct RowBounds {
    entity: MenuEntity,
    parent: Option<Uuid>,
    top: f64,
    height: f64,
    clip: Option<(f64, f64)>,
}

/// Координаты строк относительно содержимого прокручиваемого списка.
/// Обычная прокрутка не меняет эти координаты.
#[derive(Clone)]
pub(super) struct Geometry {
    epoch: u64,
    width: f64,
    height: f64,
    content_height: f64,
    rows: Rc<Vec<RowBounds>>,
}

impl Geometry {
    fn target_at_offset(
        &self,
        source: MenuEntity,
        viewport_y: f64,
        offset: f64,
    ) -> Option<DropTarget> {
        find_target(
            &self.rows,
            source,
            viewport_y + offset,
            offset,
            offset + self.height,
        )
    }
}

fn find_target(
    rows: &[RowBounds],
    source: MenuEntity,
    y: f64,
    visible_top: f64,
    visible_bottom: f64,
) -> Option<DropTarget> {
    let mut nearest = None;
    for row in rows {
        let (top, bottom) = row
            .clip
            .map_or((row.top, row.top + row.height), |(top, bottom)| {
                (top.max(row.top), bottom.min(row.top + row.height))
            });
        if bottom <= top || bottom < visible_top || top > visible_bottom {
            continue;
        }
        if y >= top && y <= bottom {
            return target(source, row.entity, row.parent, (y - row.top) / row.height);
        }
        // Обрезанная часть строки не должна становиться расширенной зоной попадания.
        if row.clip.is_some() && y >= row.top && y <= row.top + row.height {
            continue;
        }
        let (distance, fraction) = if y < top {
            (top - y, 0.0)
        } else {
            (y - bottom, 1.0)
        };
        if let Some(target) = target(source, row.entity, row.parent, fraction)
            && distance <= 12.0
            && nearest.is_none_or(|(best, _)| distance < best)
        {
            nearest = Some((distance, target));
        }
    }
    nearest.map(|(_, target)| target)
}

/// Определяет цель по кешу координат строк и текущему смещению прокрутки.
/// Повторное измерение необходимо только при изменении геометрии списка.
pub(super) async fn hit(
    mut touch: Touch,
    viewport: Option<Rc<MountedData>>,
    source: MenuEntity,
    point: (f64, f64),
) -> Option<DropTarget> {
    let element = viewport?;
    for _ in 0..3 {
        let viewport = element.get_client_rect().await.ok()?;
        let (x, y) = point;
        if x < viewport.origin.x
            || x > viewport.origin.x + viewport.size.width
            || y < viewport.origin.y
            || y > viewport.origin.y + viewport.size.height
        {
            return None;
        }
        let content_height = element.get_scroll_size().await.ok()?.height;
        let epoch = *touch.geometry_epoch.peek();
        let cached = touch.geometry.peek().clone();
        let animating = touch
            .geometry_until
            .peek()
            .is_some_and(|until| until > Instant::now());
        let geometry = match cached.filter(|cached| {
            !animating
                && cached.epoch == epoch
                && cached.width == viewport.size.width
                && cached.height == viewport.size.height
                && cached.content_height == content_height
        }) {
            Some(cached) => cached,
            None => {
                let offset = element.get_scroll_offset().await.ok()?.y;
                let open_folders = touch.open_folders.peek().clone();
                let rows = touch.rows.peek().clone();
                let clips = touch.folder_clips.peek().clone();
                let clips: HashMap<_, _> = futures_util::future::join_all(
                    clips
                        .into_iter()
                        .filter(|(id, _)| open_folders.contains(id))
                        .map(|(id, element)| async move {
                            let rect = element.get_client_rect().await.ok()?;
                            let top = rect.origin.y - viewport.origin.y + offset;
                            Some((id, (top, top + rect.size.height)))
                        }),
                )
                .await
                .into_iter()
                .flatten()
                .collect();
                let measured = futures_util::future::join_all(
                    rows.into_iter()
                        .filter(|(_, row)| {
                            row.parent
                                .is_none_or(|parent| open_folders.contains(&parent))
                        })
                        .map(|(entity, row)| {
                            let clip = row.parent.and_then(|id| clips.get(&id).copied());
                            async move {
                                if row.parent.is_some() && clip.is_none() {
                                    return None;
                                }
                                let rect = row.element.get_client_rect().await.ok()?;
                                Some(RowBounds {
                                    entity,
                                    parent: row.parent,
                                    top: rect.origin.y - viewport.origin.y + offset,
                                    height: rect.size.height,
                                    clip,
                                })
                            }
                        }),
                )
                .await;
                // Не сохраняем измерения, сделанные во время изменения состава строк или прокрутки.
                let final_offset = element.get_scroll_offset().await.ok()?.y;
                if *touch.geometry_epoch.peek() != epoch || (final_offset - offset).abs() > 0.1 {
                    crate::features::runtime::sleep_ms(16).await;
                    continue;
                }
                let complete = measured.iter().all(Option::is_some);
                let mut rows = measured.into_iter().flatten().collect::<Vec<_>>();
                rows.sort_by(|a, b| a.top.total_cmp(&b.top));
                let geometry = Geometry {
                    epoch,
                    width: viewport.size.width,
                    height: viewport.size.height,
                    content_height,
                    rows: Rc::new(rows),
                };
                debug!(
                    row_count = geometry.rows.len(),
                    "rebuilt server layout touch geometry"
                );
                if complete && !animating {
                    touch.geometry.set(Some(geometry.clone()));
                }
                geometry
            }
        };
        // Координаты содержимого стабильны, но смещение могло измениться во время измерений.
        let offset = element.get_scroll_offset().await.ok()?.y;
        if *touch.geometry_epoch.peek() != geometry.epoch {
            debug!("discarded server layout hit after geometry changed");
            crate::features::runtime::sleep_ms(16).await;
            continue;
        }
        return geometry.target_at_offset(source, y - viewport.origin.y, offset);
    }
    debug!("server layout hit geometry remained unstable");
    None
}

#[cfg(test)]
mod tests;
