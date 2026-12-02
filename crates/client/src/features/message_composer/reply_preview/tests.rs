use dioxus::dioxus_core::Mutation;

use super::*;

fn app() -> Element {
    rsx! {
        ReplyPreview {
            target: Some(ReplyTarget {
                message_id: "original".into(),
                author: "Автор".into(),
                body: "Исходное сообщение".into(),
            }),
            busy: false,
            on_cancel: |_| {},
        }
    }
}

#[test]
fn preview_observes_its_intrinsic_content_height() {
    let initial = VirtualDom::new(app).rebuild_to_vec();

    assert!(initial.edits.iter().any(|mutation| matches!(
        mutation,
        Mutation::NewEventListener { name } if name == "resize"
    )));
    assert!(format!("{initial:?}").contains("height: 0px"));
}
