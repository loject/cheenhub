//! Регистрация и очистка визуальных якорей строк и миниатюр.

use super::{Anchor, Anchors, Motion, RowKey};
use dioxus::prelude::*;
use std::rc::Rc;
use uuid::Uuid;

/// Регистрирует внешний якорь строки; CSS transform применяется только к его потомку.
pub(in crate::features::server_layout) fn use_anchor(
    motion: Option<Motion>,
    entity: Option<RowKey>,
    parent: Option<Uuid>,
) -> (EventHandler<MountedEvent>, EventHandler<MountedEvent>) {
    use_registered_anchor(motion.map(|motion| motion.anchors), entity, parent)
}

/// Регистрирует миниатюру закрытой папки отдельно от полноразмерной строки.
pub(in crate::features::server_layout) fn use_preview_anchor(
    motion: Option<Motion>,
    entity: Option<RowKey>,
    parent: Uuid,
) -> EventHandler<MountedEvent> {
    let (layout, surface) =
        use_registered_anchor(motion.map(|motion| motion.previews), entity, Some(parent));
    EventHandler::new(move |event: MountedEvent| {
        layout.call(event.clone());
        surface.call(event);
    })
}

fn use_registered_anchor(
    anchors: Option<Signal<Anchors>>,
    entity: Option<RowKey>,
    parent: Option<Uuid>,
) -> (EventHandler<MountedEvent>, EventHandler<MountedEvent>) {
    let mut own = use_signal(|| None::<Rc<MountedData>>);
    let mut surface = use_signal(|| None::<Rc<MountedData>>);
    let mut registered = use_signal(|| None::<RowKey>);
    use_effect(use_reactive!(|entity, parent| {
        let (Some(mut anchors), Some(element), Some(surface)) = (anchors, own(), surface()) else {
            return;
        };
        if let Some(old) = (*registered.peek()).filter(|old| Some(*old) != entity) {
            remove(anchors, old, &element);
        }
        if let Some(entity) = entity {
            anchors.with_mut(|rows| {
                rows.insert(
                    entity,
                    Anchor {
                        parent,
                        layout: element,
                        surface,
                    },
                );
            });
        }
        registered.set(entity);
    }));
    use_drop(move || {
        if let (Some(anchors), Some(entity), Some(element)) =
            (anchors, *registered.peek(), own.peek().as_ref())
        {
            remove(anchors, entity, element);
        }
    });
    (
        EventHandler::new(move |event: MountedEvent| own.set(Some(event.data()))),
        EventHandler::new(move |event: MountedEvent| surface.set(Some(event.data()))),
    )
}

fn remove(mut anchors: Signal<Anchors>, entity: RowKey, element: &Rc<MountedData>) {
    if anchors
        .peek()
        .get(&entity)
        .is_some_and(|anchor| Rc::ptr_eq(&anchor.layout, element))
    {
        anchors.with_mut(|rows| {
            rows.remove(&entity);
        });
    }
}
