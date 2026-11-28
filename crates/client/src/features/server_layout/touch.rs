//! Распознавание сенсорных жестов без зависимости от платформенного DOM.

use super::interaction::{Interaction, MenuEntity, MenuTarget};
use dioxus::prelude::*;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use uuid::Uuid;
use web_time::Instant;

const HOLD_MS: u128 = 400;
const MOVE_THRESHOLD: f64 = 8.0;
const CLICK_SUPPRESSION_MS: u128 = 600;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Phase {
    Press,
    Scroll,
    Drag,
}

#[derive(Clone, Copy)]
pub(super) struct Gesture {
    pub(super) id: i32,
    pub(super) source: MenuEntity,
    pub(super) origin: (f64, f64),
    pub(super) point: (f64, f64),
    pub(super) started: Instant,
    pub(super) phase: Phase,
    /// Поколение координат, изменяемое при перемещении указателя.
    position_epoch: u64,
}

impl Gesture {
    /// Проверяет, что измерение относится к текущим координатам того же перетаскивания.
    pub(super) fn matches_drag_sample(self, sample: Self) -> bool {
        self.id == sample.id
            && self.started == sample.started
            && self.source == sample.source
            && self.phase == Phase::Drag
            && sample.phase == Phase::Drag
            && self.position_epoch == sample.position_epoch
    }
}

fn next_phase(phase: Phase, elapsed_ms: u128, distance: f64) -> Phase {
    if phase != Phase::Press || distance < MOVE_THRESHOLD {
        return phase;
    }
    if elapsed_ms >= HOLD_MS {
        Phase::Drag
    } else {
        Phase::Scroll
    }
}

fn scroll_delta(previous_phase: Phase, origin: f64, previous: f64, current: f64) -> f64 {
    let start = if previous_phase == Phase::Scroll {
        previous
    } else {
        origin
    };
    start - current
}

fn is_current_drag(
    source: MenuEntity,
    epoch: u64,
    current: Option<MenuEntity>,
    current_epoch: u64,
) -> bool {
    current == Some(source) && epoch == current_epoch
}

#[derive(Clone)]
pub(super) struct Row {
    pub(super) parent: Option<Uuid>,
    pub(super) element: Rc<MountedData>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Touch {
    pub(super) gesture: Signal<Option<Gesture>>,
    pub(super) rows: Signal<HashMap<MenuEntity, Row>>,
    pub(super) open_folders: Signal<HashSet<Uuid>>,
    pub(super) geometry: Signal<Option<super::touch_targets::Geometry>>,
    pub(super) geometry_epoch: Signal<u64>,
    pub(super) geometry_until: Signal<Option<Instant>>,
    pub(super) folder_clips: Signal<HashMap<Uuid, Rc<MountedData>>>,
    suppress: Signal<Option<(MenuEntity, Instant)>>,
    name: Signal<String>,
    scroll_epoch: Signal<u64>,
    scroll: Coroutine<(u64, f64)>,
}

pub(super) fn use_touch(viewport: Signal<Option<Rc<MountedData>>>) -> Touch {
    let scroll_epoch = use_signal(|| 0_u64);
    let scroll = super::touch_runtime::use_scroll(viewport, scroll_epoch);
    Touch {
        gesture: use_signal(|| None),
        rows: use_signal(HashMap::new),
        open_folders: use_signal(HashSet::new),
        geometry: use_signal(|| None),
        geometry_epoch: use_signal(|| 0),
        geometry_until: use_signal(|| None),
        folder_clips: use_signal(HashMap::new),
        suppress: use_signal(|| None),
        name: use_signal(String::new),
        scroll_epoch,
        scroll,
    }
}

impl Touch {
    /// Инвалидирует координаты при изменении состава или расположения строк.
    pub(super) fn invalidate_geometry(mut self) {
        self.geometry_epoch
            .with_mut(|epoch| *epoch = epoch.wrapping_add(1));
        self.geometry.set(None);
        self.geometry_until
            .set(Some(Instant::now() + std::time::Duration::from_millis(240)));
    }

    /// Исключает скрытые строки из измерений независимо от CSS и платформы.
    pub(super) fn folder_visibility(mut self, folder: Uuid, opened: bool) {
        let changed = self.open_folders.with_mut(|folders| {
            if opened {
                folders.insert(folder)
            } else {
                folders.remove(&folder)
            }
        });
        if changed {
            self.invalidate_geometry();
        }
    }

    pub(super) fn start(
        mut self,
        interaction: Interaction,
        source: MenuEntity,
        name: String,
        event: PointerEvent,
    ) {
        if event.pointer_type() != "touch" || !event.is_primary() {
            return;
        }
        if self.gesture.peek().is_some() {
            return;
        }
        // Новое касание отменяет ещё не завершённое измерение предыдущего перетаскивания.
        interaction.clear_drag();
        self.scroll_epoch
            .with_mut(|epoch| *epoch = epoch.wrapping_add(1));
        let point = event.client_coordinates();
        self.invalidate_geometry();
        self.suppress.set(None);
        self.name.set(name);
        self.gesture.set(Some(Gesture {
            id: event.pointer_id(),
            source,
            origin: (point.x, point.y),
            point: (point.x, point.y),
            started: Instant::now(),
            phase: Phase::Press,
            position_epoch: 0,
        }));
    }

    pub(super) fn update(mut self, interaction: Interaction, event: &PointerEvent) {
        let Some(mut gesture) = *self.gesture.peek() else {
            return;
        };
        if gesture.id != event.pointer_id() {
            return;
        }
        let point = event.client_coordinates();
        let previous = gesture.point;
        gesture.point = (point.x, point.y);
        if gesture.point != previous {
            gesture.position_epoch = gesture.position_epoch.wrapping_add(1);
        }
        let distance = (point.x - gesture.origin.0).hypot(point.y - gesture.origin.1);
        let next = next_phase(
            gesture.phase,
            gesture.started.elapsed().as_millis(),
            distance,
        );
        if next == Phase::Drag && gesture.phase != Phase::Drag {
            interaction.begin(gesture.source);
        }
        if next == Phase::Scroll {
            let delta = scroll_delta(gesture.phase, gesture.origin.1, previous.1, point.y);
            if delta != 0.0 {
                self.scroll.send((*self.scroll_epoch.peek(), delta));
            }
        }
        gesture.phase = next;
        self.gesture.set(Some(gesture));
    }

    pub(super) fn release(
        mut self,
        interaction: Interaction,
        event: &PointerEvent,
        viewport: Signal<Option<Rc<MountedData>>>,
    ) {
        self.update(interaction, event);
        let Some(gesture) = *self.gesture.peek() else {
            return;
        };
        if gesture.id != event.pointer_id() {
            return;
        }
        self.gesture.set(None);
        match gesture.phase {
            Phase::Drag => {
                self.suppress.set(Some((gesture.source, Instant::now())));
                let epoch = *interaction.drag_epoch.peek();
                spawn(async move {
                    let element = viewport.peek().clone();
                    let target =
                        super::touch_targets::hit(self, element, gesture.source, gesture.point)
                            .await;
                    if !is_current_drag(
                        gesture.source,
                        epoch,
                        *interaction.dragged.peek(),
                        *interaction.drag_epoch.peek(),
                    ) {
                        debug!("discarded superseded touch drop");
                        return;
                    }
                    if let Some(target) = target {
                        if !target.needs_delay() {
                            interaction.enter(target);
                        }
                        interaction.finish(target);
                    } else {
                        interaction.clear_drag();
                    }
                });
            }
            Phase::Press
                if gesture.started.elapsed().as_millis() >= HOLD_MS && interaction.enabled =>
            {
                self.suppress.set(Some((gesture.source, Instant::now())));
                let mut menu = interaction.menu;
                menu.set(Some(MenuTarget {
                    entity: gesture.source,
                    name: self.name.peek().clone(),
                    y: gesture.point.1,
                }));
                debug!("opened server layout menu by long press");
            }
            Phase::Scroll => self.suppress.set(Some((gesture.source, Instant::now()))),
            Phase::Press => {}
        }
    }

    /// Отменяет только жест указателя, для которого получено событие отмены.
    pub(super) fn cancel_pointer(self, pointer_id: i32) -> bool {
        let matches = self
            .gesture
            .peek()
            .is_some_and(|gesture| gesture.id == pointer_id);
        if matches {
            self.cancel();
        }
        matches
    }

    pub(super) fn cancel(mut self) {
        self.scroll_epoch
            .with_mut(|epoch| *epoch = epoch.wrapping_add(1));
        let gesture = *self.gesture.peek();
        if let Some(gesture) = gesture {
            self.suppress.set(Some((gesture.source, Instant::now())));
        }
        self.gesture.set(None);
    }

    pub(super) fn blocks_click(self, source: MenuEntity) -> bool {
        self.gesture.peek().is_some_and(|gesture| {
            gesture.source == source
                && (gesture.phase != Phase::Press
                    || gesture.started.elapsed().as_millis() >= HOLD_MS)
        }) || self.suppress.peek().is_some_and(|(entity, time)| {
            entity == source && time.elapsed().as_millis() < CLICK_SUPPRESSION_MS
        })
    }

    pub(super) fn blocks_context(self) -> bool {
        self.gesture.peek().is_some()
            || self
                .suppress
                .peek()
                .is_some_and(|(_, time)| time.elapsed().as_millis() < CLICK_SUPPRESSION_MS)
    }
}

/// Регистрирует измеряемую строку только на время жизни её компонента.
pub(super) fn use_row(
    touch: Option<Touch>,
    entity: Option<MenuEntity>,
    parent: Option<Uuid>,
) -> EventHandler<MountedEvent> {
    let mut own = use_signal(|| None::<Rc<MountedData>>);
    let mut registered = use_signal(|| None::<MenuEntity>);
    use_effect(use_reactive!(|entity, parent| {
        let Some(mut touch) = touch else {
            return;
        };
        let Some(element) = own() else {
            return;
        };
        let previous = *registered.peek();
        if let Some(previous) = previous.filter(|previous| Some(*previous) != entity) {
            remove_row(touch, previous, &element);
        }
        if let Some(entity) = entity {
            touch.rows.with_mut(|rows| {
                rows.insert(entity, Row { parent, element });
            });
            touch.invalidate_geometry();
        }
        registered.set(entity);
    }));
    use_drop(move || {
        if let (Some(touch), Some(entity), Some(element)) =
            (touch, *registered.peek(), own.peek().as_ref())
        {
            remove_row(touch, entity, element);
        }
    });
    EventHandler::new(move |event: MountedEvent| own.set(Some(event.data())))
}

fn remove_row(mut touch: Touch, entity: MenuEntity, element: &Rc<MountedData>) {
    let same = touch
        .rows
        .peek()
        .get(&entity)
        .is_some_and(|row| Rc::ptr_eq(&row.element, element));
    if same {
        touch.rows.with_mut(|rows| {
            rows.remove(&entity);
        });
        touch.invalidate_geometry();
    }
}

/// Регистрирует границы фактически раскрытой области, чтобы обрезанные строки не принимали drop.
pub(super) fn use_folder_clip(touch: Option<Touch>, folder: Uuid) -> EventHandler<MountedEvent> {
    let mut own = use_signal(|| None::<Rc<MountedData>>);
    use_drop(move || {
        if let (Some(mut touch), Some(own)) = (touch, own.peek().as_ref())
            && touch
                .folder_clips
                .peek()
                .get(&folder)
                .is_some_and(|element| Rc::ptr_eq(element, own))
        {
            touch.folder_clips.with_mut(|clips| {
                clips.remove(&folder);
            });
            touch.invalidate_geometry();
        }
    });
    EventHandler::new(move |event: MountedEvent| {
        if let Some(mut touch) = touch {
            let element = event.data();
            own.set(Some(element.clone()));
            touch.folder_clips.with_mut(|clips| {
                clips.insert(folder, element);
            });
            touch.invalidate_geometry();
        }
    })
}

#[cfg(test)]
mod tests;
