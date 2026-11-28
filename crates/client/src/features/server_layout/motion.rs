//! Измеряет устойчивые позиции строк и анимирует их визуальные перемещения.

use super::{interaction::MenuEntity, touch::Touch};
use dioxus::prelude::*;
use std::{collections::HashMap, rc::Rc};
use uuid::Uuid;
use web_time::Instant;

mod anchors;
pub(super) use anchors::{use_anchor, use_preview_anchor};
mod flight;
mod flight_runtime;
mod reorder;
use flight::{FLIGHT_MS, Flight, VisualRect, flight_keys};
use flight_runtime::retarget;
use reorder::{reordered_rows, update_offsets};

/// Идентичность визуального элемента, независимая от готовности сетевой раскладки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum RowKey {
    /// Сервер из каталога.
    Server(Uuid),
    /// Персональная папка серверов.
    Folder(Uuid),
}

impl RowKey {
    /// Возвращает стабильный ключ сервера из каталога.
    pub(super) fn server(id: &str) -> Option<Self> {
        Uuid::parse_str(id).ok().map(Self::Server)
    }
}

#[derive(Clone)]
struct Anchor {
    parent: Option<Uuid>,
    layout: Rc<MountedData>,
    surface: Rc<MountedData>,
}

type Anchors = HashMap<RowKey, Anchor>;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Motion {
    anchors: Signal<Anchors>,
    offsets: Signal<HashMap<RowKey, Reorder>>,
    previews: Signal<Anchors>,
    flights: Signal<HashMap<RowKey, Flight>>,
}

impl Motion {
    /// Возвращает текущие неинтерактивные визуальные копии перемещаемых серверов.
    pub(super) fn flights(self) -> HashMap<RowKey, Flight> {
        (self.flights)()
    }
    /// Проверяет, заменён ли аватар строки временной визуальной копией.
    pub(super) fn flying(self, key: Option<RowKey>) -> bool {
        key.is_some_and(|key| (self.flights)().contains_key(&key))
    }

    /// Формирует CSS-переход для внутренней поверхности, не меняя измеряемый якорь.
    pub(super) fn style(self, entity: Option<RowKey>) -> String {
        entity
            .and_then(|entity| (self.offsets)().get(&entity).copied())
            .map_or_else(String::new, |reorder| {
                let offset = reorder.delta;
                let name = if reorder.alternate {
                    "server-layout-reorder-a"
                } else {
                    "server-layout-reorder-b"
                };
                format!("--rail-from-y: {offset}px; --rail-reorder-name: {name};")
            })
    }
}

/// Измеряет геометрию после изменения структуры, сохраняя координаты содержимого при прокрутке.
pub(super) fn use_motion(
    touch: Touch,
    viewport: Signal<Option<Rc<MountedData>>>,
    topology: Vec<(RowKey, Option<Uuid>)>,
    dragged: Signal<Option<MenuEntity>>,
) -> Motion {
    let mut motion = Motion {
        anchors: use_signal(HashMap::new),
        offsets: use_signal(HashMap::new),
        previews: use_signal(HashMap::new),
        flights: use_signal(HashMap::new),
    };
    let mut previous = use_signal(HashMap::<RowKey, Position>::new);
    let mut previous_visuals = use_signal(HashMap::<RowKey, VisualRect>::new);
    let mut previous_topology = use_signal(|| topology.clone());
    let mut previous_folders = use_signal(|| touch.open_folders.peek().clone());
    let mut epoch = use_signal(|| 0_u64);
    let mut flight_batch = use_signal(|| 0_u64);
    let mut settle = use_signal(|| 0_u64);
    use_effect(use_reactive!(|topology| {
        let _ = settle();
        let rows = (motion.anchors)();
        let previews = (motion.previews)();
        let folders = (touch.open_folders)();
        let element = viewport();
        let dragging = dragged().is_some();
        epoch.with_mut(|value| *value = value.wrapping_add(1));
        let current_epoch = *epoch.peek();
        let structure_changed = *previous_topology.peek() != topology;
        // Изменение состава сохраняет плавность потока; переносы между родителями используют отдельный визуальный слой.
        let same_members = {
            let old = previous_topology.peek();
            old.len() == topology.len() && old.iter().all(|row| topology.contains(row))
        };
        let folders_changed = *previous_folders.peek() != folders;
        // Не поглощаем изменение топологии, пока пользователь управляет строкой.
        // После завершения жеста эффект повторится с исходной геометрией.
        if structure_changed && dragging {
            debug!("deferred server layout structural motion until drag ends");
            return;
        }
        // Активные переходы завершаются независимо от начала следующего жеста.
        // Цели перетаскивания измеряются по текущим визуальным координатам.
        spawn(async move {
            let Some(element) = element else {
                return;
            };
            if folders_changed && !structure_changed && !dragging {
                crate::features::runtime::sleep_ms(220).await;
            }
            if *epoch.peek() != current_epoch {
                return;
            }
            // Не фиксируем новую топологию, пока её видимые якоря ещё монтируются.
            if topology.iter().any(|(key, parent)| {
                parent.is_none_or(|id| folders.contains(&id))
                    && !rows.get(key).is_some_and(|anchor| anchor.parent == *parent)
            }) {
                return;
            }
            let (measured, visuals) = loop {
                if *epoch.peek() != current_epoch {
                    return;
                }
                let Ok(view) = element.get_client_rect().await else {
                    return;
                };
                let Ok(offset) = element.get_scroll_offset().await else {
                    return;
                };
                let measured = futures_util::future::join_all(
                    rows.iter()
                        .map(|(&key, anchor)| (key, anchor.clone()))
                        .filter(|(_, anchor)| {
                            anchor.parent.is_none_or(|parent| folders.contains(&parent))
                        })
                        .map(|(entity, anchor)| async move {
                            let (layout, surface) = futures_util::join!(
                                anchor.layout.get_client_rect(),
                                anchor.surface.get_client_rect()
                            );
                            let layout = layout.ok()?;
                            let surface = surface.ok()?;
                            Some((
                                entity,
                                Measurement {
                                    parent: anchor.parent,
                                    layout: layout.origin.y - view.origin.y + offset.y,
                                    shift: surface.origin.y - layout.origin.y,
                                },
                                VisualRect {
                                    x: layout.origin.x - view.origin.x + offset.x,
                                    y: layout.origin.y - view.origin.y + offset.y,
                                    w: layout.size.width,
                                    h: layout.size.height.min(48.0),
                                },
                            ))
                        }),
                )
                .await;
                let Ok(final_offset) = element.get_scroll_offset().await else {
                    return;
                };
                if *epoch.peek() != current_epoch {
                    return;
                }
                if (final_offset.y - offset.y).abs() > 0.1 {
                    debug!("retrying server layout measurement after scroll");
                    crate::features::runtime::sleep_ms(16).await;
                    if *epoch.peek() != current_epoch {
                        return;
                    }
                    continue;
                }
                let mut geometry = HashMap::new();
                let mut visuals = HashMap::new();
                for (key, measurement, rect) in measured.into_iter().flatten() {
                    geometry.insert(key, measurement);
                    visuals.insert(key, rect);
                }
                let hidden = topology
                    .iter()
                    .filter(|(_, parent)| parent.is_some_and(|id| !folders.contains(&id)))
                    .copied();
                for (key, parent) in hidden {
                    let rect = if let Some(anchor) =
                        previews.get(&key).filter(|anchor| anchor.parent == parent)
                    {
                        anchor
                            .layout
                            .get_client_rect()
                            .await
                            .ok()
                            .map(|rect| VisualRect {
                                x: rect.origin.x - view.origin.x + offset.x,
                                y: rect.origin.y - view.origin.y + offset.y,
                                w: rect.size.width,
                                h: rect.size.height,
                            })
                    } else {
                        None
                    };
                    if let Some(rect) = rect.or_else(|| {
                        parent
                            .and_then(|id| visuals.get(&RowKey::Folder(id)))
                            .map(|rect| VisualRect {
                                x: rect.x + 18.0,
                                y: rect.y + 18.0 + parent_shift(&geometry, parent),
                                w: 12.0,
                                h: 12.0,
                            })
                    }) {
                        visuals.insert(key, rect);
                    }
                }
                let Ok(final_offset) = element.get_scroll_offset().await else {
                    return;
                };
                if *epoch.peek() != current_epoch {
                    return;
                }
                if (final_offset.y - offset.y).abs() > 0.1 {
                    crate::features::runtime::sleep_ms(16).await;
                    continue;
                }
                break (geometry, visuals);
            };
            let next = positions(&measured);
            if structure_changed && !dragging {
                let old_topology = previous_topology.peek().clone();
                let mut old_visuals = previous_visuals.peek().clone();
                let now = Instant::now();
                let active = motion.flights.peek().clone();
                {
                    let offsets = motion.offsets.peek();
                    let old_folders = previous_folders.peek();
                    for &(key, parent) in &old_topology {
                        if let Some(rect) = old_visuals.get_mut(&key) {
                            *rect = active.get(&key).map_or_else(
                                || {
                                    flight_origin(
                                        *rect,
                                        key,
                                        parent,
                                        parent.is_some_and(|id| old_folders.contains(&id)),
                                        &offsets,
                                        now,
                                    )
                                },
                                |flight| flight.current(now),
                            );
                        }
                    }
                }
                let mut flights = active.clone();
                let keys = flight_keys(&old_topology, &topology, &old_visuals, &visuals);
                if !keys.is_empty() {
                    flight_batch.with_mut(|value| *value = value.wrapping_add(1));
                    let batch = *flight_batch.peek();
                    for key in keys {
                        if let (Some(from), Some(to)) = (old_visuals.get(&key), visuals.get(&key)) {
                            flights.insert(key, Flight::new(*from, *to, batch, now));
                        }
                    }
                    motion.flights.set(flights);
                    debug!(batch, "started cross-folder server layout motion");
                    let flight_viewport = element.clone();
                    spawn(async move {
                        // Конечная точка движется вместе со сворачиванием исходной строки.
                        // Пока существует перелёт, обновляем только его цели, не весь список.
                        while now.elapsed().as_millis() < u128::from(FLIGHT_MS + 30) {
                            crate::features::runtime::sleep_ms(24).await;
                            if !motion
                                .flights
                                .peek()
                                .values()
                                .any(|flight| flight.batch == batch)
                            {
                                return;
                            }
                            retarget(motion, touch, &flight_viewport, batch).await;
                        }
                        motion
                            .flights
                            .with_mut(|flights| flights.retain(|_, flight| flight.batch != batch));
                    });
                }
            }
            // Храним базовую геометрию без унаследованного transform папки.
            // Текущее смещение восстановим при следующем прерывании перехода.
            let mut base_visuals = visuals;
            for &(key, parent) in &topology {
                if let Some(rect) = base_visuals.get_mut(&key) {
                    rect.y -= parent_shift(&measured, parent);
                }
            }
            previous_visuals.set(base_visuals);
            if structure_changed && !dragging {
                let reordered =
                    (!same_members).then(|| reordered_rows(&previous_topology.peek(), &topology));
                let started = Instant::now();
                let offsets = update_offsets(
                    &previous.peek(),
                    &next,
                    &measured,
                    reordered.as_ref(),
                    &motion.offsets.peek(),
                    started,
                );
                motion.offsets.set(offsets);
                debug!(
                    rows = next.len(),
                    "updated server layout motion without interrupting unaffected rows"
                );
                spawn(async move {
                    crate::features::runtime::sleep_ms(210).await;
                    let now = Instant::now();
                    motion
                        .offsets
                        .with_mut(|offsets| offsets.retain(|_, offset| !offset.finished(now)));
                });
            }
            previous_topology.set(topology.clone());
            previous.set(next);
            previous_folders.set(folders);
            if (structure_changed && !same_members) || (folders_changed && dragging) {
                crate::features::runtime::sleep_ms(220).await;
                if *previous_topology.peek() == topology {
                    // Следующее измерение должно учитывать уже завершившееся изменение высоты.
                    settle.with_mut(|value| *value = value.wrapping_add(1));
                }
            }
        });
    }));
    motion
}

#[derive(Clone, Copy)]
struct Reorder {
    delta: f64,
    alternate: bool,
    started: Instant,
}

impl Reorder {
    fn finished(self, now: Instant) -> bool {
        now.saturating_duration_since(self.started).as_millis() >= 180
    }

    fn current(self, now: Instant) -> f64 {
        // Повторяет cubic-bezier(.2,.8,.2,1) и длительность 180 мс из Tailwind.
        let progress =
            (now.saturating_duration_since(self.started).as_secs_f64() / 0.180).clamp(0.0, 1.0);
        if progress == 0.0 || progress == 1.0 {
            return self.delta * (1.0 - progress);
        }
        let bezier = |t: f64, a: f64, b: f64| {
            3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t.powi(2) * b + t.powi(3)
        };
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..16 {
            let t = (low + high) / 2.0;
            if bezier(t, 0.2, 0.2) < progress {
                low = t;
            } else {
                high = t;
            }
        }
        self.delta * (1.0 - bezier((low + high) / 2.0, 0.8, 1.0))
    }
}

fn flight_origin(
    mut rect: VisualRect,
    key: RowKey,
    parent: Option<Uuid>,
    expanded: bool,
    offsets: &HashMap<RowKey, Reorder>,
    now: Instant,
) -> VisualRect {
    let shift = |key| {
        offsets
            .get(&key)
            .map_or(0.0, |reorder| reorder.current(now))
    };
    rect.y += parent.map_or(0.0, |id| shift(RowKey::Folder(id)));
    if parent.is_none() || expanded {
        rect.y += shift(key);
    }
    rect
}

#[derive(Clone, Copy)]
struct Measurement {
    parent: Option<Uuid>,
    layout: f64,
    shift: f64,
}

#[derive(Clone, Copy)]
struct Position {
    parent: Option<Uuid>,
    y: f64,
}

fn parent_shift(rows: &HashMap<RowKey, Measurement>, parent: Option<Uuid>) -> f64 {
    parent
        .and_then(|id| rows.get(&RowKey::Folder(id)))
        .map_or(0.0, |row| row.shift)
}

fn positions(rows: &HashMap<RowKey, Measurement>) -> HashMap<RowKey, Position> {
    rows.iter()
        .map(|(&key, row)| {
            (
                key,
                Position {
                    parent: row.parent,
                    y: row.layout - parent_shift(rows, row.parent),
                },
            )
        })
        .collect()
}

fn displacement(
    old: &HashMap<RowKey, Position>,
    next: &HashMap<RowKey, Position>,
    measured: &HashMap<RowKey, Measurement>,
    reordered: Option<&std::collections::HashSet<RowKey>>,
) -> HashMap<RowKey, f64> {
    let absolute: HashMap<_, _> = next
        .iter()
        .filter(|(key, _)| reordered.is_none_or(|rows| rows.contains(key)))
        .filter_map(|(&key, position)| {
            let previous = old.get(&key)?;
            let shift = measured.get(&key)?.shift;
            let inherited = if previous.parent == position.parent {
                parent_shift(measured, position.parent)
            } else {
                parent_shift(measured, previous.parent)
            };
            Some((key, previous.y + shift + inherited - position.y))
        })
        .collect();
    absolute
        .iter()
        .filter_map(|(&key, &delta)| {
            let inherited = next.get(&key)?.parent.map_or(0.0, |id| {
                absolute
                    .get(&RowKey::Folder(id))
                    .copied()
                    .unwrap_or_else(|| parent_shift(measured, Some(id)))
            });
            let delta = delta - inherited;
            (delta.is_finite() && delta.abs() > 0.5).then_some((key, delta))
        })
        .collect()
}

#[cfg(test)]
mod tests;
