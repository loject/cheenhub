//! Удерживает закрывающийся слой до окончания короткого визуального перехода.

use dioxus::prelude::*;
use std::{collections::HashMap, hash::Hash, time::Duration};
use web_time::Instant;

/// Возвращает текущие данные или последние данные закрывающегося слоя.
/// Закрытый слой должен быть inert и не принимать пользовательские команды.
pub(super) fn use_presence<T: Clone + PartialEq + 'static>(
    current: Option<T>,
) -> Option<(T, bool)> {
    let mut retained = use_signal(|| current.clone());
    let mut epoch = use_signal(|| 0_u64);
    use_effect(use_reactive!(|current| {
        epoch.with_mut(|value| *value = value.wrapping_add(1));
        if let Some(value) = current.clone() {
            retained.set(Some(value));
        } else if retained.peek().is_some() {
            let closing = *epoch.peek();
            spawn(async move {
                crate::features::runtime::sleep_ms(180).await;
                if *epoch.peek() == closing {
                    retained.set(None);
                }
            });
        }
    }));
    current
        .map(|value| (value, true))
        .or_else(|| retained().map(|value| (value, false)))
}

/// Сбрасывает черновик и возвращает фокус при повторном открытии удерживаемого диалога.
/// Внешний визуальный слой остаётся смонтированным и плавно обращает переход.
pub(super) fn use_dialog_reopen(open: bool, reset: EventHandler<()>) -> EventHandler<MountedEvent> {
    let mut was_open = use_signal(|| open);
    let mut form = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut epoch = use_signal(|| 0_u64);
    use_effect(use_reactive!(|open| {
        if *was_open.peek() == open {
            return;
        }
        was_open.set(open);
        epoch.with_mut(|value| *value = value.wrapping_add(1));
        let generation = *epoch.peek();
        if open {
            reset.call(());
            debug!("reset retained server layout dialog after reopening");
            if let Some(element) = form.peek().clone() {
                spawn(async move {
                    if *epoch.peek() != generation {
                        return;
                    }
                    if let Err(error) = element.set_focus(true).await {
                        debug!(%error, "could not focus reopened server layout dialog");
                    }
                });
            }
        }
    }));
    EventHandler::new(move |event: MountedEvent| form.set(Some(event.data())))
}

type Retained<T> = (T, Option<Instant>);
const ROW_EXIT_MS: u32 = 200;

fn merge_rows<T: Clone, K: Eq + Hash>(
    previous: &[Retained<T>],
    current: &[T],
    key: impl Fn(&T) -> K,
    now: Instant,
) -> Vec<Retained<T>> {
    let indices: HashMap<_, _> = current
        .iter()
        .enumerate()
        .map(|(index, item)| (key(item), index))
        .collect();
    let mut exits = vec![Vec::new(); current.len() + 1];
    let mut slot = current.len();
    for (item, deadline) in previous.iter().rev() {
        if let Some(&index) = indices.get(&key(item)) {
            slot = index;
            continue;
        }
        let deadline = deadline.unwrap_or(now + Duration::from_millis(u64::from(ROW_EXIT_MS)));
        if deadline > now {
            exits[slot].push((item.clone(), Some(deadline)));
        }
    }
    for bucket in &mut exits {
        bucket.reverse();
    }
    let mut result = Vec::with_capacity(current.len() + previous.len());
    for (index, mut bucket) in exits.into_iter().enumerate() {
        result.append(&mut bucket);
        if let Some(item) = current.get(index) {
            result.push((item.clone(), None));
        }
    }
    result
}

/// Удерживает удаляемые строки в прежних слотах до завершения выхода.
/// Возвращает флаг доступности; закрытые строки не должны участвовать во вводе.
pub(super) fn use_rows<T, K>(
    current: Vec<T>,
    key: impl Fn(&T) -> K + Copy + 'static,
) -> Vec<(T, bool)>
where
    T: Clone + PartialEq + 'static,
    K: Eq + Hash + 'static,
{
    let mut retained = use_signal(|| {
        current
            .iter()
            .cloned()
            .map(|item| (item, None))
            .collect::<Vec<Retained<T>>>()
    });
    use_effect(use_reactive!(|current| {
        let now = Instant::now();
        let merged = merge_rows(&retained.peek(), &current, key, now);
        let has_exits = merged.iter().any(|(_, deadline)| deadline.is_some());
        if *retained.peek() != merged {
            retained.set(merged);
        }
        if has_exits {
            spawn(async move {
                crate::features::runtime::sleep_ms(ROW_EXIT_MS + 20).await;
                let now = Instant::now();
                retained.with_mut(|rows| {
                    rows.retain(|(_, deadline)| deadline.is_none_or(|deadline| deadline > now))
                });
            });
        }
    }));
    merge_rows(&retained(), &current, key, Instant::now())
        .into_iter()
        .map(|(item, deadline)| (item, deadline.is_none()))
        .collect()
}

#[cfg(test)]
mod tests;
