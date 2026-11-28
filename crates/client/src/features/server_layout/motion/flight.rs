//! Траектория аватара при смене родителя, независимая от высоты строк.

use super::RowKey;
use std::collections::HashMap;
use std::time::Duration;
use uuid::Uuid;
use web_time::Instant;

/// Прямоугольник аватара в координатах прокручиваемого содержимого, в CSS-пикселях.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct VisualRect {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
}

/// Активная траектория между двумя представлениями одного сервера.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::features::server_layout) struct Flight {
    pub(super) from: VisualRect,
    pub(super) to: VisualRect,
    /// Поколение перелёта для отмены устаревших задач.
    pub(in crate::features::server_layout) batch: u64,
    pub(super) started: Instant,
    duration: Duration,
    alternate: bool,
}

pub(super) const FLIGHT_MS: u32 = 200;

impl Flight {
    /// Создаёт перелёт между визуальными представлениями сервера.
    pub(super) fn new(from: VisualRect, to: VisualRect, batch: u64, started: Instant) -> Self {
        Self {
            from,
            to,
            batch,
            started,
            duration: Duration::from_millis(u64::from(FLIGHT_MS)),
            alternate: false,
        }
    }

    /// Меняет цель без скачка текущей позиции и без продления исходного перехода.
    pub(super) fn retarget(&mut self, to: VisualRect, now: Instant) -> bool {
        let remaining = self
            .duration
            .saturating_sub(now.saturating_duration_since(self.started));
        if remaining.is_zero() || self.to == to {
            return false;
        }
        self.from = self.current(now);
        self.to = to;
        self.started = now;
        self.duration = remaining;
        self.alternate = !self.alternate;
        true
    }

    /// CSS-координаты назначения и преобразование из исходного прямоугольника.
    pub(in crate::features::server_layout) fn style(self) -> String {
        let (from, to) = (self.from, self.to);
        let animation = if self.alternate {
            "server-layout-flight-b"
        } else {
            "server-layout-flight-a"
        };
        format!(
            "left: {}px; top: {}px; width: {}px; height: {}px; --flight-x: {}px; --flight-y: {}px; --flight-sx: {}; --flight-sy: {}; --flight-duration: {}ms; --flight-name: {};",
            to.x,
            to.y,
            to.w,
            to.h,
            from.x - to.x,
            from.y - to.y,
            from.w / to.w.max(1.0),
            from.h / to.h.max(1.0),
            self.duration.as_secs_f64() * 1000.0,
            animation
        )
    }

    pub(super) fn current(self, now: Instant) -> VisualRect {
        let t = (now.saturating_duration_since(self.started).as_secs_f64()
            / self.duration.as_secs_f64())
        .clamp(0.0, 1.0);
        let t = 1.0 - (1.0 - t).powi(3);
        let mix = |a, b| a + (b - a) * t;
        VisualRect {
            x: mix(self.from.x, self.to.x),
            y: mix(self.from.y, self.to.y),
            w: mix(self.from.w, self.to.w),
            h: mix(self.from.h, self.to.h),
        }
    }
}

// Миниатюра закрытой папки и полноценная строка имеют один визуальный UUID.
pub(super) fn flight_keys(
    old: &[(RowKey, Option<Uuid>)],
    next: &[(RowKey, Option<Uuid>)],
    before: &HashMap<RowKey, VisualRect>,
    after: &HashMap<RowKey, VisualRect>,
) -> Vec<RowKey> {
    let parents: HashMap<_, _> = old.iter().copied().collect();
    next.iter()
        .filter_map(|&(key, parent)| {
            if !matches!(key, RowKey::Server(_)) {
                return None;
            }
            let previous = *parents.get(&key)?;
            let a = before.get(&key)?;
            let b = after.get(&key)?;
            let changed = previous != parent;
            (changed && ((a.x - b.x).abs() + (a.y - b.y).abs() + (a.w - b.w).abs()) > 0.5)
                .then_some(key)
        })
        .collect()
}

#[cfg(test)]
mod tests;
