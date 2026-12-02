use super::*;

fn message(id: &str, body: &str, edited_at: Option<&str>) -> TextChatMessage {
    TextChatMessage {
        id: id.into(),
        server_id: "server".into(),
        room_id: "room".into(),
        author_user_id: "author".into(),
        author_nickname: "Автор".into(),
        author_avatar_url: None,
        body: body.into(),
        attachments: vec![],
        delivery_status: None,
        reply: None,
        created_at: "2026-11-29T00:00:00Z".into(),
        edited_at: edited_at.map(str::to_owned),
    }
}

fn reply(id: &str, original_body: &str, edited_at: Option<&str>) -> TextChatMessage {
    let mut reply = message(id, "Ответ", None);
    reply.reply = Some(TextChatReply {
        message_id: "original".into(),
        author_nickname: Some("Автор".into()),
        body: Some(original_body.into()),
        edited_at: edited_at.map(str::to_owned),
        unavailable: false,
    });
    reply
}

#[test]
fn edit_before_creation_preserves_newer_body() {
    let mut changes = MessageChanges::default();
    changes.record_edit(message(
        "original",
        "Новый текст",
        Some("2026-11-29T12:00:00Z"),
    ));
    let mut messages = vec![message("original", "Старый текст", None)];
    changes.reconcile(&mut messages);
    assert_eq!(messages[0].body, "Новый текст");
}

#[test]
fn reordered_edits_do_not_roll_back_quote_when_original_is_not_loaded() {
    let mut changes = MessageChanges::default();
    changes.record_edit(message(
        "original",
        "Новый текст",
        Some("2026-11-29T12:00:00Z"),
    ));
    changes.record_edit(message(
        "original",
        "Старый текст",
        Some("2026-11-29T11:00:00Z"),
    ));
    let mut messages = vec![reply("answer", "Первый текст", None)];
    changes.reconcile(&mut messages);
    assert_eq!(
        messages[0].reply.as_ref().unwrap().body.as_deref(),
        Some("Новый текст")
    );
}

#[test]
fn deletion_before_late_page_or_creation_removes_original_and_quote() {
    let mut changes = MessageChanges::default();
    changes.record_deletion("original");
    changes.record_edit(message(
        "original",
        "Позднее событие",
        Some("2026-11-29T12:00:00Z"),
    ));
    let mut messages = vec![
        message("original", "Старый текст", None),
        reply("answer", "Старый текст", None),
    ];
    changes.reconcile(&mut messages);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, "answer");
    assert!(is_deleted_reply(messages[0].reply.as_ref().unwrap()));
    assert!(changes.edits.is_empty());
}

#[test]
fn newer_projection_survives_older_edit_of_reply() {
    let mut current = reply("answer", "Новый оригинал", Some("2026-11-29T13:00:00Z"));
    let mut incoming = reply("answer", "Старый оригинал", Some("2026-11-29T12:00:00Z"));
    incoming.body = "Изменённый ответ".into();
    incoming.edited_at = Some("2026-11-29T14:00:00Z".into());
    assert!(merge_message_edit(&mut current, &incoming));
    assert_eq!(current.body, "Изменённый ответ");
    assert_eq!(
        current.reply.unwrap().body.as_deref(),
        Some("Новый оригинал")
    );
}

#[test]
fn temporarily_unavailable_projection_can_recover_but_deleted_cannot() {
    let mut unavailable = reply("answer", "", None);
    let quote = unavailable.reply.as_mut().unwrap();
    quote.body = None;
    quote.author_nickname = None;
    quote.unavailable = true;
    let available = reply("answer", "Оригинал", None);
    assert!(merge_message_edit(&mut unavailable, &available));
    assert_eq!(
        unavailable.reply.as_ref().unwrap().body.as_deref(),
        Some("Оригинал")
    );
    mark_reply_original_deleted(std::slice::from_mut(&mut unavailable), "original");
    assert!(!merge_message_edit(&mut unavailable, &available));
    assert!(is_deleted_reply(unavailable.reply.as_ref().unwrap()));
}

#[test]
fn projection_from_newer_page_wins_for_all_quotes_of_original() {
    let mut changes = MessageChanges::default();
    let mut messages = vec![
        reply("first", "Старый текст", None),
        reply("second", "Новый текст", Some("2026-11-29T12:00:00Z")),
    ];
    changes.reconcile(&mut messages);
    assert!(
        messages
            .iter()
            .all(|message| message.reply.as_ref().unwrap().body.as_deref() == Some("Новый текст"))
    );
}

#[test]
fn unavailable_quote_is_not_rebuilt_from_loaded_original() {
    let mut changes = MessageChanges::default();
    let mut answer = reply("answer", "", None);
    let quote = answer.reply.as_mut().unwrap();
    quote.body = None;
    quote.author_nickname = None;
    quote.unavailable = true;

    let mut messages = vec![
        message("original", "Устаревший текст", None),
        answer.clone(),
    ];
    changes.reconcile(&mut messages);

    assert_eq!(messages[1].reply, answer.reply);
}
