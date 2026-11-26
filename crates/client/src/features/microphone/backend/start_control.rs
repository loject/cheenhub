//! Отмена одной попытки запуска микрофона независимо от UI scope.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// Управляет ресурсами одной незавершённой попытки захвата.
#[derive(Clone, Default)]
pub(crate) struct MicrophoneStartControl(Rc<State>);

#[derive(Default)]
struct State {
    cancelled: Cell<bool>,
    cleanup: RefCell<Vec<Box<dyn FnOnce()>>>,
}

impl MicrophoneStartControl {
    /// Немедленно освобождает зарегистрированные ресурсы этой попытки.
    pub(crate) fn cancel(&self) {
        if self.0.cancelled.replace(true) {
            return;
        }
        let cleanup = std::mem::take(&mut *self.0.cleanup.borrow_mut());
        for release in cleanup.into_iter().rev() {
            release();
        }
    }

    /// Освобождает поздний ресурс сразу, если попытка уже отменена.
    pub(crate) fn register_cleanup(&self, release: impl FnOnce() + 'static) {
        if self.is_cancelled() {
            release();
        } else {
            self.0.cleanup.borrow_mut().push(Box::new(release));
        }
    }

    /// Проверяет отмену без обращения к уничтоженному Dioxus scope.
    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.cancelled.get()
    }

    /// Передаёт ответственность за освобождение опубликованной сессии её владельцу.
    pub(crate) fn disarm(&self) {
        self.0.cleanup.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests;
