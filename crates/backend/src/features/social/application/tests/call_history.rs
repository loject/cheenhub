//! Проверки приватности, счётчика и идемпотентности истории звонков.

use cheenhub_contracts::rest::{DmCallEvent, MarkDmConversationReadRequest};
use chrono::Utc;
use uuid::Uuid;

use crate::features::social::{CallHistoryRecord, SocialError, record_call_event};

use super::{
    list_dm_conversations, list_dm_messages, mark_dm_conversation_read, setup_pair, user_id,
};

#[tokio::test]
async fn missed_room_invite_is_visible_only_to_recipient_and_is_unread_once() {
    let pair = setup_pair().await;
    let caller = user_id(&pair.alice_user_id);
    let recipient = user_id(&pair.bob_user_id);
    let source_id = Uuid::new_v4();
    let record = CallHistoryRecord {
        source_id,
        caller_user_id: caller,
        recipient_user_id: recipient,
        sender_user_id: caller,
        event: DmCallEvent::RoomInviteMissed {
            server_name: "Сервер".to_owned(),
            room_name: "Общая".to_owned(),
        },
        visible_to_user_id: Some(recipient),
        occurred_at: Utc::now(),
    };

    record_call_event(&pair.state, record).await.unwrap();
    record_call_event(
        &pair.state,
        CallHistoryRecord {
            source_id,
            caller_user_id: caller,
            recipient_user_id: recipient,
            sender_user_id: caller,
            event: DmCallEvent::RoomInviteMissed {
                server_name: "Сервер".to_owned(),
                room_name: "Общая".to_owned(),
            },
            visible_to_user_id: Some(recipient),
            occurred_at: Utc::now(),
        },
    )
    .await
    .unwrap();

    let recipient_history =
        list_dm_messages(&pair.state, &recipient, pair.conversation_id.clone(), None)
            .await
            .unwrap();
    assert_eq!(recipient_history.messages.len(), 1);
    assert!(matches!(
        recipient_history.messages[0].call_event,
        Some(DmCallEvent::RoomInviteMissed { .. })
    ));
    let caller_history = list_dm_messages(&pair.state, &caller, pair.conversation_id.clone(), None)
        .await
        .unwrap();
    assert!(caller_history.messages.is_empty());
    assert_eq!(
        list_dm_conversations(&pair.state, &recipient)
            .await
            .unwrap()
            .conversations[0]
            .unread_count,
        1
    );
    assert_eq!(
        list_dm_conversations(&pair.state, &caller)
            .await
            .unwrap()
            .conversations[0]
            .unread_count,
        0
    );

    let hidden_id = recipient_history.messages[0].id.clone();
    assert!(matches!(
        mark_dm_conversation_read(
            &pair.state,
            &caller,
            pair.conversation_id.clone(),
            MarkDmConversationReadRequest {
                last_read_message_id: hidden_id.clone()
            }
        )
        .await,
        Err(SocialError::BadRequest(_))
    ));
    let read = mark_dm_conversation_read(
        &pair.state,
        &recipient,
        pair.conversation_id,
        MarkDmConversationReadRequest {
            last_read_message_id: hidden_id,
        },
    )
    .await
    .unwrap();
    assert_eq!(read.conversation_unread_count, 0);
}

#[tokio::test]
async fn declined_and_ended_calls_are_shared_without_unread_increment() {
    let pair = setup_pair().await;
    let caller = user_id(&pair.alice_user_id);
    let recipient = user_id(&pair.bob_user_id);
    let now = Utc::now();
    for event in [
        DmCallEvent::DirectDeclined,
        DmCallEvent::DirectEnded {
            duration_seconds: 95,
        },
    ] {
        record_call_event(
            &pair.state,
            CallHistoryRecord {
                source_id: Uuid::new_v4(),
                caller_user_id: caller,
                recipient_user_id: recipient,
                sender_user_id: recipient,
                event,
                visible_to_user_id: None,
                occurred_at: now,
            },
        )
        .await
        .unwrap();
    }

    for viewer in [caller, recipient] {
        let history = list_dm_messages(&pair.state, &viewer, pair.conversation_id.clone(), None)
            .await
            .unwrap();
        assert_eq!(history.messages.len(), 2);
        assert!(history.messages.iter().any(|m| matches!(
            m.call_event,
            Some(DmCallEvent::DirectEnded {
                duration_seconds: 95
            })
        )));
        assert_eq!(
            list_dm_conversations(&pair.state, &viewer)
                .await
                .unwrap()
                .conversations[0]
                .unread_count,
            0
        );
    }
}
