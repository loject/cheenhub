//! Поведение прокрутки текстового чата.

use std::rc::Rc;

use dioxus::html::geometry::PixelsVector2D;
use dioxus::prelude::*;

const BOTTOM_SCROLL_THRESHOLD: f64 = 24.0;
const OLDER_PAGE_SCROLL_THRESHOLD: f64 = 48.0;

#[derive(Clone, PartialEq)]
pub(crate) enum ScrollCommand {
    /// Мгновенно прокручивает список к последнему сообщению.
    Bottom,
    /// Плавно прокручивает список к последнему сообщению.
    SmoothBottom,
    /// Сохраняет видимую позицию после добавления сообщений выше текущего окна.
    Preserve { offset_y: f64, height: f64 },
    /// Восстанавливает сообщение и смещение внутри него после обновления истории.
    Restore {
        anchor: super::scroll_anchor::ScrollAnchor,
    },
    /// Переходит к выбранному сообщению с учётом расстояния и предпочтений движения.
    Jump {
        /// Целевое сообщение и версия пользовательского взаимодействия.
        anchor: super::scroll_anchor::ScrollAnchor,
    },
}

pub(super) async fn update_scroll_state(
    element: Rc<MountedData>,
    is_near_bottom: Signal<bool>,
    has_more: Signal<bool>,
    older_loading: Signal<bool>,
    initial_loading: Signal<bool>,
    load_older: Callback,
) {
    update_near_bottom_state(element.clone(), is_near_bottom).await;
    let Ok(offset) = element.get_scroll_offset().await else {
        return;
    };
    if should_load_older(offset.y, has_more(), older_loading(), initial_loading()) {
        load_older.call(());
    }
}

pub(crate) async fn capture_scroll_position(element: Rc<MountedData>) -> Option<(f64, f64)> {
    let offset = element.get_scroll_offset().await.ok()?;
    let scroll_size = element.get_scroll_size().await.ok()?;

    Some((offset.y, scroll_size.height))
}

/// Обновляет признак того, что пользователь находится рядом с нижней границей списка.
pub(crate) async fn update_near_bottom_state(
    element: Rc<MountedData>,
    mut is_near_bottom: Signal<bool>,
) {
    let Ok(offset) = element.get_scroll_offset().await else {
        return;
    };
    let Ok(scroll_size) = element.get_scroll_size().await else {
        return;
    };
    let Ok(rect) = element.get_client_rect().await else {
        return;
    };
    is_near_bottom.set(is_offset_near_bottom(
        offset.y,
        scroll_size.height,
        rect.size.height,
    ));
}

/// Применяет отложенную команду прокрутки к списку сообщений.
pub(crate) async fn apply_scroll_command(element: Rc<MountedData>, command: ScrollCommand) {
    match command {
        ScrollCommand::Bottom => {
            let Ok(scroll_size) = element.get_scroll_size().await else {
                return;
            };
            let _ = element
                .scroll(
                    PixelsVector2D::new(0.0, scroll_size.height),
                    ScrollBehavior::Instant,
                )
                .await;
        }
        ScrollCommand::SmoothBottom => {
            let Ok(scroll_size) = element.get_scroll_size().await else {
                return;
            };
            let _ = element
                .scroll(
                    PixelsVector2D::new(0.0, scroll_size.height),
                    ScrollBehavior::Smooth,
                )
                .await;
        }
        ScrollCommand::Restore { .. } | ScrollCommand::Jump { .. } => {
            // Якорь применяется реестром сообщений после монтирования целевой группы.
        }
        ScrollCommand::Preserve { offset_y, height } => {
            let Ok(scroll_size) = element.get_scroll_size().await else {
                return;
            };
            let next_offset = preserved_scroll_offset(offset_y, height, scroll_size.height);
            let _ = element
                .scroll(
                    PixelsVector2D::new(0.0, next_offset),
                    ScrollBehavior::Instant,
                )
                .await;
        }
    }
}

fn should_load_older(
    offset_y: f64,
    has_more: bool,
    older_loading: bool,
    initial_loading: bool,
) -> bool {
    offset_y <= OLDER_PAGE_SCROLL_THRESHOLD && has_more && !older_loading && !initial_loading
}

fn is_offset_near_bottom(offset_y: f64, scroll_height: f64, viewport_height: f64) -> bool {
    scroll_height - viewport_height - offset_y <= BOTTOM_SCROLL_THRESHOLD
}

fn preserved_scroll_offset(offset_y: f64, previous_height: f64, next_height: f64) -> f64 {
    (offset_y + next_height - previous_height).max(0.0)
}

#[cfg(test)]
mod tests;
