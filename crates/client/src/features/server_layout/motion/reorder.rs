//! Определяет перестановки сохранившихся строк независимо от входа и выхода соседей.

use super::{Measurement, Position, Reorder, RowKey, displacement};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;
use web_time::Instant;

// Сравниваем только строки, оставшиеся в том же родителе: изменение высоты
// входящих и уходящих строк уже анимируется CSS, переносы — отдельным слоем.
pub(super) fn reordered_rows(
    old: &[(RowKey, Option<Uuid>)],
    next: &[(RowKey, Option<Uuid>)],
) -> HashSet<RowKey> {
    let old_members: HashSet<_> = old.iter().copied().collect();
    let next_members: HashSet<_> = next.iter().copied().collect();
    let mut indices = HashMap::new();
    let mut counts = HashMap::<Option<Uuid>, usize>::new();
    for &(key, parent) in old {
        if next_members.contains(&(key, parent)) {
            let index = counts.entry(parent).or_default();
            indices.insert(key, *index);
            *index += 1;
        }
    }
    counts.clear();
    next.iter()
        .filter_map(|&(key, parent)| {
            if !old_members.contains(&(key, parent)) {
                return None;
            }
            let index = counts.entry(parent).or_default();
            let changed = indices
                .get(&key)
                .is_some_and(|previous| *previous != *index);
            *index += 1;
            changed.then_some(key)
        })
        .collect()
}

// Сохраняем незатронутые переходы с исходным дедлайном. Перезапуск меняет
// имя keyframes относительно конкретной строки, а не общего номера пакета.
pub(super) fn update_offsets(
    old: &HashMap<RowKey, Position>,
    next: &HashMap<RowKey, Position>,
    measured: &HashMap<RowKey, Measurement>,
    reordered: Option<&HashSet<RowKey>>,
    active: &HashMap<RowKey, Reorder>,
    now: Instant,
) -> HashMap<RowKey, Reorder> {
    let mut result = HashMap::new();
    for (&key, &offset) in active {
        if reordered.is_some_and(|rows| !rows.contains(&key))
            && old
                .get(&key)
                .zip(next.get(&key))
                .is_some_and(|(a, b)| a.parent == b.parent)
            && !offset.finished(now)
        {
            result.insert(key, offset);
        }
    }
    for (key, delta) in displacement(old, next, measured, reordered) {
        result.insert(
            key,
            Reorder {
                delta,
                alternate: active.get(&key).is_some_and(|offset| !offset.alternate),
                started: now,
            },
        );
    }
    result
}
