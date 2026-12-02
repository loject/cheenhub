use super::*;

fn open_history() -> Element {
    rsx! {
        ChatHistoryStatus {
            loading: false,
            initial_error: Some("Контрольный текст ошибки".to_owned()),
            has_messages: true,
            on_retry: |_| {},
        }
    }
}

fn first_load() -> Element {
    rsx! {
        ChatHistoryStatus {
            loading: false,
            initial_error: Some("Контрольный текст ошибки".to_owned()),
            has_messages: false,
            on_retry: |_| {},
        }
    }
}

#[test]
fn inline_error_is_limited_to_first_load() {
    let open = VirtualDom::new(open_history).rebuild_to_vec();
    let initial = VirtualDom::new(first_load).rebuild_to_vec();

    assert!(!format!("{open:?}").contains("Контрольный текст ошибки"));
    assert!(format!("{initial:?}").contains("Контрольный текст ошибки"));
}
