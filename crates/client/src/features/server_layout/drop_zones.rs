//! Зоны сортировки и группировки, общие для серверов и папок.

use super::interaction::{DropTarget, Interaction};
use dioxus::prelude::*;

#[component]
pub(super) fn DropZones(
    interaction: Interaction,
    before: Option<DropTarget>,
    after: Option<DropTarget>,
    center: Option<DropTarget>,
) -> Element {
    let hovered = (interaction.hover)();
    let active = interaction.enabled && (interaction.dragged)().is_some();
    let has_center = center.is_some();
    let zones = [
        (
            before,
            if has_center {
                "top-0 h-1/4"
            } else {
                "top-0 h-1/2"
            },
            "top-0",
        ),
        (center, "top-1/4 h-1/2", ""),
        (
            after,
            if has_center {
                "bottom-0 h-1/4"
            } else {
                "bottom-0 h-1/2"
            },
            "bottom-0",
        ),
    ];
    let zones = zones
        .into_iter()
        .enumerate()
        .map(|(index, (target, class, edge))| {
            let hover = hovered.filter(|hover| Some(hover.target) == target);
            (
                index,
                target,
                class,
                edge,
                active && hover.is_some(),
                hover.is_some_and(|hover| hover.armed),
            )
        });
    rsx! {
        for (index,target,class,edge,shown,armed) in zones {
            if let Some(target) = target {
                div { key: "{index}", class: "server-layout-drop-zone absolute inset-x-0 {class} z-20", "data-active": "{active}", "aria-hidden": "true",
                    ondragover: move |event| { if active { event.prevent_default(); interaction.enter(target); } },
                    ondragleave: move |event| { if active { event.stop_propagation(); interaction.leave(target); } },
                    ondrop: move |event| { if active { event.prevent_default(); event.stop_propagation(); interaction.finish(target); } },
                    if index == 1 {
                        div { class: if armed { "server-layout-drop-marker pointer-events-none absolute inset-0 rounded-lg border-2 border-accent bg-accent/30" } else { "server-layout-drop-marker pointer-events-none absolute inset-0 rounded-lg border-2 border-dashed border-accent/70 bg-accent/10" }, "data-open": "{shown}" }
                    } else {
                        div { class: "server-layout-drop-marker pointer-events-none absolute inset-x-0 {edge} h-1 rounded-full bg-accent", "data-open": "{shown}" }
                    }
                }
            }
        }
    }
}
