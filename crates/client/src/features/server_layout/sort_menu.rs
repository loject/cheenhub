//! Контекстное меню персонального порядка серверов.

use super::interaction::MenuAction;
use dioxus::prelude::*;
use std::rc::Rc;

fn navigation_index(key: &Key, focused: Option<usize>, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        Key::Named(NamedKey::ArrowDown) => Some(focused.map_or(0, |index| (index + 1) % count)),
        Key::Named(NamedKey::ArrowUp) => {
            Some(focused.map_or(
                count - 1,
                |index| if index == 0 { count - 1 } else { index - 1 },
            ))
        }
        Key::Named(NamedKey::Home) => Some(0),
        Key::Named(NamedKey::End) => Some(count - 1),
        _ => None,
    }
}

#[component]
pub(super) fn SortMenu(
    name: String,
    commands: Vec<(String, MenuAction)>,
    y: f64,
    open: bool,
    on_action: EventHandler<MenuAction>,
    on_close: EventHandler<()>,
) -> Element {
    let top = format!("clamp(8px, {y}px, max(8px, calc(100dvh - 220px)))");
    let style = format!("top: {top}; max-height: min(60dvh, calc(100dvh - {top} - 8px));");
    let count = commands.len();
    let mut items = use_signal(|| vec![None::<Rc<MountedData>>; count]);
    let mut focused = use_signal(|| None::<usize>);
    let mut menu_element = use_signal(|| None::<Rc<MountedData>>);
    let mut focus_epoch = use_signal(|| 0_u64);
    use_effect(use_reactive!(|open| {
        let element = menu_element();
        focus_epoch.with_mut(|epoch| *epoch = epoch.wrapping_add(1));
        let epoch = *focus_epoch.peek();
        if open && let Some(element) = element {
            focused.set(None);
            spawn(async move {
                if *focus_epoch.peek() != epoch {
                    return;
                }
                if let Err(error) = element.set_focus(true).await {
                    debug!(%error, "could not focus opened server layout menu");
                }
            });
        }
    }));
    rsx! {
        button {
            r#type: "button", tabindex: "-1",
            class: "fixed inset-0 z-[999] cursor-default",
            "aria-label": "Закрыть меню сортировки",
            onclick: move |_| on_close.call(()),
            oncontextmenu: move |event| { event.prevent_default(); on_close.call(()); },
        }
        div {
            role: "menu", "aria-label": "Порядок серверов", tabindex: "-1",
            onmounted: move |event| menu_element.set(Some(event.data())),
            class: "fixed left-[76px] z-[1000] w-56 max-w-[calc(100vw-84px)] overflow-y-auto rounded-2xl border border-zinc-800 bg-zinc-950 p-1.5 shadow-2xl",
            style,
            onclick: move |event| event.stop_propagation(),
            onkeydown: move |event| {
                let key = event.key();
                if key == Key::Named(NamedKey::Escape) {
                    event.prevent_default(); event.stop_propagation(); on_close.call(());
                } else if let Some(index) = navigation_index(&key, *focused.peek(), count) {
                    event.prevent_default(); event.stop_propagation();
                    let item = items.peek().get(index).cloned().flatten();
                    if let Some(item) = item {
                        spawn(async move {
                            if let Err(error) = item.set_focus(true).await {
                                debug!(%error, "could not focus server layout menu item");
                            }
                        });
                    }
                }
            },
            p { class: "truncate px-3 py-2 text-xs font-semibold text-zinc-400", "{name}" }
            if commands.is_empty() {
                p { role: "status", class: "px-3 py-2 text-xs text-zinc-400", "Добавь ещё один сервер, чтобы изменить порядок или создать папку." }
                button { r#type: "button", class: "w-full rounded-xl px-3 py-2 text-left text-sm text-zinc-200 hover:bg-zinc-800", onclick: move |_| on_close.call(()), "Закрыть" }
            }
            for (index,(label, action)) in commands.into_iter().enumerate() {
                button {
                    key: "{index}", r#type: "button", role: "menuitem",
                    onmounted: move |event| items.with_mut(|items| {
                        if let Some(item) = items.get_mut(index) { *item = Some(event.data()); }
                    }),
                    onfocus: move |_| focused.set(Some(index)),
                    class: "w-full rounded-xl px-3 py-2 text-left text-sm text-zinc-200 hover:bg-zinc-800 focus-visible:outline focus-visible:outline-accent",
                    onclick: move |_| on_action.call(action.clone()),
                    "{label}"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
