//! Эксклюзивные межвкладочные транзакции через Web Locks API.
//!
//! Прямой вызов API согласован для кеша раскладки. Динамические привязки
//! позволяют не включать нестабильные API web-sys для всей сборки.

use js_sys::{Function, Object, Promise, Reflect};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

const RETRY_DELAYS_MS: [u32; 5] = [20, 40, 80, 160, 320];

/// Читает сохранённые записи независимо от доступности Web Locks API.
pub(super) async fn read<T>(operation: impl FnOnce() -> T) -> Result<T, String> {
    Ok(operation())
}

fn describe(error: JsValue) -> String {
    format!("Web Locks: {error:?}")
}

/// Выполняет операцию только внутри callback полученной блокировки.
/// При недоступности API или занятой блокировке кеш остаётся неизменным.
pub(super) async fn with_lock<T: 'static>(
    key: &str,
    operation: impl FnOnce() -> T + 'static,
) -> Result<T, String> {
    let window = web_sys::window().ok_or_else(|| "Web Locks: window unavailable".to_owned())?;
    let manager =
        Reflect::get(window.navigator().as_ref(), &JsValue::from_str("locks")).map_err(describe)?;
    if manager.is_null() || manager.is_undefined() {
        return Err("Web Locks API unavailable".to_owned());
    }
    let request = Reflect::get(&manager, &JsValue::from_str("request"))
        .map_err(describe)?
        .dyn_into::<Function>()
        .map_err(describe)?;
    let options = Object::new();
    if !Reflect::set(
        &options,
        &JsValue::from_str("mode"),
        &JsValue::from_str("exclusive"),
    )
    .map_err(describe)?
        || !Reflect::set(&options, &JsValue::from_str("ifAvailable"), &JsValue::TRUE)
            .map_err(describe)?
    {
        return Err("Web Locks: could not configure exclusive request".to_owned());
    }
    let pending = Rc::new(RefCell::new((Some(operation), None)));
    for delay in RETRY_DELAYS_MS
        .into_iter()
        .map(Some)
        .chain(std::iter::once(None))
    {
        // Callback не владеет операцией: отмена Rust future удаляет её даже при запоздалом вызове JS.
        let weak = Rc::downgrade(&pending);
        let callback = Closure::wrap(Box::new(move |lock: JsValue| -> JsValue {
            if !lock.is_null() && !lock.is_undefined() {
                if let Some(pending) = weak.upgrade() {
                    let operation = pending.borrow_mut().0.take();
                    if let Some(operation) = operation {
                        let result = operation();
                        pending.borrow_mut().1 = Some(result);
                    }
                }
            }
            JsValue::UNDEFINED
        }) as Box<dyn FnMut(JsValue) -> JsValue>)
        .into_js_value();
        let promise = request
            .call3(&manager, &JsValue::from_str(key), &options, &callback)
            .map_err(describe)?
            .dyn_into::<Promise>()
            .map_err(describe)?;
        JsFuture::from(promise).await.map_err(describe)?;
        if let Some(result) = pending.borrow_mut().1.take() {
            return Ok(result);
        }
        if let Some(delay) = delay {
            crate::features::runtime::sleep_ms(delay).await;
        }
    }
    Err("Web Locks: cache lock remained busy".to_owned())
}
