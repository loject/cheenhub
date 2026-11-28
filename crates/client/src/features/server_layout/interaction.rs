//! Локальные намерения меню и состояния перетаскивания элементов списка.

use cheenhub_contracts::server_layout::{LayoutOperation, MovePosition, ServerRef};
use dioxus::prelude::*;

#[derive(Clone, PartialEq)]
pub(super) struct MenuTarget {
    pub(super) entity: MenuEntity,
    pub(super) name: String,
    pub(super) y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum MenuEntity {
    Server(ServerRef),
    Folder(uuid::Uuid),
}

#[derive(Clone, PartialEq)]
pub(super) enum MenuAction {
    Apply(LayoutOperation),
    CreateFolder(ServerRef),
    EditFolder(uuid::Uuid, super::folder_dialog::DialogKind),
}

/// Цель перетаскивания, заданная стабильными идентификаторами.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropTarget {
    Move(MovePosition),
    Group(ServerRef),
}

/// Состояние наведения; группировка становится доступна после выдержки.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct HoverTarget {
    pub(super) target: DropTarget,
    pub(super) armed: bool,
}

const GROUP_DELAY_MS: u32 = 500;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Interaction {
    pub(super) enabled: bool,
    pub(super) touch: super::touch::Touch,
    pub(super) motion: super::motion::Motion,
    pub(super) menu: Signal<Option<MenuTarget>>,
    pub(super) dragged: Signal<Option<MenuEntity>>,
    pub(super) drag_epoch: Signal<u64>,
    pub(super) hover: Signal<Option<HoverTarget>>,
    pub(super) hover_epoch: Signal<u64>,
    pub(super) on_operation: EventHandler<LayoutOperation>,
}

impl DropTarget {
    pub(super) fn needs_delay(self) -> bool {
        matches!(
            self,
            Self::Group(_)
                | Self::Move(MovePosition::IntoFolder {
                    position: cheenhub_contracts::server_layout::FolderPosition::Last,
                    ..
                })
        )
    }

    fn operation(self, source: MenuEntity) -> Option<LayoutOperation> {
        match (source, self) {
            (MenuEntity::Server(server), Self::Group(anchor)) if server != anchor => {
                Some(LayoutOperation::CreateFolder {
                    folder_id: uuid::Uuid::new_v4(),
                    name: "Новая папка".to_owned(),
                    anchor,
                    servers: vec![anchor, server],
                })
            }
            (MenuEntity::Server(server), Self::Move(position)) => {
                Some(LayoutOperation::MoveServer { server, position })
            }
            (MenuEntity::Folder(folder_id), Self::Move(position))
                if !matches!(position, MovePosition::IntoFolder { .. }) =>
            {
                Some(LayoutOperation::MoveFolder {
                    folder_id,
                    position,
                })
            }
            _ => None,
        }
    }
}

impl Interaction {
    /// Закрывает меню; восстановлением фокуса управляет владелец слоёв.
    pub(super) fn dismiss_menu(mut self) {
        self.menu.set(None);
    }

    /// Открывает клавиатурное меню рядом с кнопкой выбранного элемента.
    pub(super) fn open_keyboard_menu(mut self, entity: MenuEntity, name: String) {
        if !self.enabled {
            return;
        }
        let element = self
            .touch
            .rows
            .peek()
            .get(&entity)
            .map(|row| row.element.clone());
        let Some(element) = element else {
            return;
        };
        let epoch = *self.drag_epoch.peek();
        spawn(async move {
            let rect = match element.get_client_rect().await {
                Ok(rect) => rect,
                Err(error) => {
                    debug!(%error, "could not locate keyboard server layout menu");
                    return;
                }
            };
            if *self.drag_epoch.peek() != epoch
                || !self
                    .touch
                    .rows
                    .peek()
                    .get(&entity)
                    .is_some_and(|row| std::rc::Rc::ptr_eq(&row.element, &element))
            {
                return;
            }
            self.menu.set(Some(MenuTarget {
                entity,
                name,
                y: rect.origin.y,
            }));
        });
    }

    pub(super) fn begin(mut self, source: MenuEntity) {
        if !self.enabled {
            return;
        }
        self.menu.set(None);
        self.clear_drag();
        self.dragged.set(Some(source));
        debug!("started server layout drag");
    }

    pub(super) fn clear_hover(mut self) {
        self.hover_epoch
            .with_mut(|value| *value = value.wrapping_add(1));
        self.hover.set(None);
    }

    pub(super) fn clear_drag(mut self) {
        self.drag_epoch
            .with_mut(|value| *value = value.wrapping_add(1));
        self.dragged.set(None);
        self.clear_hover();
    }

    pub(super) fn enter(mut self, target: DropTarget) {
        if !self.enabled || self.dragged.peek().is_none() {
            return;
        }
        if self
            .hover
            .peek()
            .is_some_and(|hover| hover.target == target)
        {
            return;
        }
        self.clear_hover();
        let delayed = target.needs_delay();
        self.hover.set(Some(HoverTarget {
            target,
            armed: !delayed,
        }));
        if delayed {
            let epoch = *self.hover_epoch.peek();
            spawn(async move {
                crate::features::runtime::sleep_ms(GROUP_DELAY_MS).await;
                if *self.hover_epoch.peek() == epoch && self.dragged.peek().is_some() {
                    self.hover.set(Some(HoverTarget {
                        target,
                        armed: true,
                    }));
                    debug!(?target, "armed server layout grouping target");
                }
            });
        }
    }

    pub(super) fn leave(self, target: DropTarget) {
        if self
            .hover
            .peek()
            .is_some_and(|hover| hover.target == target)
        {
            self.clear_hover();
        }
    }

    pub(super) fn finish(self, target: DropTarget) {
        let source = *self.dragged.peek();
        let armed = self
            .hover
            .peek()
            .is_some_and(|hover| hover.target == target && hover.armed);
        self.clear_drag();
        if self.enabled
            && armed
            && let Some(source) = source
            && let Some(operation) = target.operation(source)
        {
            self.on_operation.call(operation);
        }
    }
}

#[cfg(test)]
mod tests;
