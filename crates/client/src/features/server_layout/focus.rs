//! Восстанавливает клавиатурный фокус после закрытия слоёв сортировки.

use super::{
    folder_dialog::DialogKind,
    interaction::{MenuEntity, MenuTarget},
    touch::Touch,
};
use cheenhub_contracts::server_layout::ServerRef;
use dioxus::prelude::*;
use std::rc::Rc;
use uuid::Uuid;

pub(super) fn use_overlay_focus(
    touch: Touch,
    viewport: Signal<Option<Rc<MountedData>>>,
    menu: Signal<Option<MenuTarget>>,
    dialog: Signal<Option<(Uuid, DialogKind)>>,
    create: Signal<Option<ServerRef>>,
    pending: Signal<bool>,
) {
    let mut origin = use_signal(|| None::<MenuEntity>);
    let mut epoch = use_signal(|| 0_u64);
    use_effect(move || {
        let active = dialog()
            .map(|(id, _)| MenuEntity::Folder(id))
            .or_else(|| create().map(MenuEntity::Server))
            .or_else(|| menu().map(|target| target.entity));
        let pending = pending();
        epoch.with_mut(|value| *value = value.wrapping_add(1));
        let generation = *epoch.peek();
        if let Some(active) = active {
            origin.set(Some(active));
            return;
        }
        if pending {
            return;
        }
        let Some(target) = *origin.peek() else {
            return;
        };
        spawn(async move {
            crate::features::runtime::sleep_ms(16).await;
            if *epoch.peek() != generation
                || menu.peek().is_some()
                || dialog.peek().is_some()
                || create.peek().is_some()
            {
                return;
            }
            origin.set(None);
            let row = touch.rows.peek().get(&target).cloned();
            let element = row
                .filter(|row| {
                    row.parent
                        .is_none_or(|parent| touch.open_folders.peek().contains(&parent))
                })
                .map(|row| row.element);
            if let Some(element) = element {
                match element.set_focus(true).await {
                    Ok(()) => {
                        debug!(?target, "restored server layout overlay focus");
                        return;
                    }
                    Err(error) => debug!(%error, "could not restore server layout row focus"),
                }
            }
            if *epoch.peek() == generation {
                let element = viewport.peek().clone();
                if let Some(element) = element
                    && let Err(error) = element.set_focus(true).await
                {
                    debug!(%error, "could not restore server layout viewport focus");
                }
            }
        });
    });
}
