use cheenhub_contracts::realtime::TextChatMessage;

use super::{merge_pages, next_cursor};

fn message(id: &str) -> TextChatMessage {
    TextChatMessage {
        reply: None,
        id: id.to_owned(),
        server_id: "server".to_owned(),
        room_id: "room".to_owned(),
        author_user_id: "user".to_owned(),
        author_nickname: "Автор".to_owned(),
        author_avatar_url: None,
        body: id.to_owned(),
        attachments: Vec::new(),
        delivery_status: None,
        created_at: "2026-10-14T00:00:00Z".to_owned(),
        edited_at: None,
    }
}

#[test]
fn target_on_loaded_page_stops_pagination_even_if_more_history_exists() {
    let page = vec![message("old"), message("pin")];

    assert_eq!(next_cursor("pin", "recent", &page, true).unwrap(), None);
}

#[test]
fn absent_target_advances_to_oldest_message_on_page() {
    let page = vec![message("old"), message("recent")];

    assert_eq!(
        next_cursor("pin", "cursor", &page, true).unwrap(),
        Some("old".to_owned())
    );
}

#[test]
fn missing_target_at_end_reports_unavailable_message() {
    let page = vec![message("first")];

    assert!(next_cursor("pin", "recent", &page, false).is_err());
}

#[test]
fn repeated_cursor_and_empty_page_cannot_loop_forever() {
    assert!(next_cursor("pin", "same", &[message("same")], true).is_err());
    assert!(next_cursor("pin", "same", &[], true).is_err());
}

#[test]
fn page_merge_preserves_order_and_live_messages_without_duplicates() {
    let pages = vec![
        vec![message("three"), message("four")],
        vec![message("one"), message("two")],
    ];
    let current = vec![message("four"), message("five")];

    let merged = merge_pages(pages, current);
    let ids = merged
        .iter()
        .map(|message| message.id.as_str())
        .collect::<Vec<_>>();

    assert_eq!(ids, ["one", "two", "three", "four", "five"]);
}

#[test]
fn page_merge_keeps_newest_revision_of_overlapping_messages() {
    let mut fresh = message("same");
    fresh.body = "Новый текст".into();
    fresh.edited_at = Some("2026-10-14T12:00:00Z".into());
    let pages = vec![vec![message("old"), fresh.clone()]];
    let merged = merge_pages(pages, vec![message("same"), message("live")]);
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[1], fresh);
    assert_eq!(merged[2].id, "live");
}

#[test]
fn second_jump_replaces_pending_search() {
    use crate::features::{
        application_focus::ApplicationFocusContext,
        realtime::create_handle,
        server_registry::use_server_registry,
        toast::{ToastHandle, ToastProvider},
    };
    use dioxus::prelude::*;

    struct JumpOutcome {
        first_target: Option<String>,
        highlighted: Option<String>,
        loading: bool,
    }

    thread_local! {
        static RESULT: std::cell::RefCell<Option<JumpOutcome>> =
            const { std::cell::RefCell::new(None) };
    }

    #[component]
    fn NavigationCase() -> Element {
        let realtime = use_context_provider(create_handle);
        let target = super::HistoryTarget {
            realtime,
            registry: use_server_registry(),
            server_id: "server".into(),
            room_id: "room".into(),
        };
        let messages = use_signal(|| vec![message("loaded")]);
        let pending_scroll = use_signal(|| None);
        let list_element = use_signal(|| None);
        let layout = use_signal(Default::default);
        let motion_probe = use_signal(|| None);
        let anchors = super::super::scroll_anchor_runtime::use_anchor_elements(
            list_element,
            pending_scroll,
            messages,
            layout,
            motion_probe,
        );
        let history = super::HistoryState {
            messages,
            changes: use_signal(Default::default),
            appearing_message_ids: use_signal(Vec::new),
            has_more: use_signal(|| true),
            initial_loading: use_signal(|| false),
            initial_error: use_signal(|| None),
            toast: use_context::<ToastHandle>(),
            older_loading: use_signal(|| false),
            older_error: use_signal(|| None),
            list_element,
            is_near_bottom: use_signal(|| true),
            pending_scroll,
            anchor_elements: anchors,
        };
        let navigation = super::use_message_navigation();
        use_hook(move || {
            navigation.jump(target.clone(), history, anchors, "older".into());
            let first_target = navigation.busy();
            navigation.jump(target, history, anchors, "loaded".into());
            RESULT.set(Some(JumpOutcome {
                first_target,
                highlighted: navigation.highlighted(),
                loading: *history.older_loading.peek(),
            }));
        });
        rsx! {}
    }

    fn app() -> Element {
        let focused = use_signal(|| true);
        use_context_provider(|| ApplicationFocusContext::new(focused));
        rsx! { ToastProvider { NavigationCase {} } }
    }

    VirtualDom::new(app).rebuild_in_place();

    let outcome = RESULT.take().expect("сценарий навигации должен отработать");
    assert_eq!(outcome.first_target.as_deref(), Some("older"));
    assert_eq!(outcome.highlighted.as_deref(), Some("loaded"));
    assert!(!outcome.loading);
}
