//! Запись типизированных событий voice в историю личных сообщений.
//!
//! Здесь создаются записи и уведомления social; происхождение событий и их
//! преобразование в типы истории остаются в модуле voice_chat.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use cheenhub_contracts::realtime::SocialChangeReason;
use cheenhub_contracts::rest::DmCallEvent;

use crate::features::social::domain::DmMessage;
use crate::features::social::realtime::notify_social_changed;
use crate::state::AppState;

/// Одна окончательная запись жизненного цикла звонка или приглашения.
///
/// `source_id` делает запись идемпотентной; `visible_to_user_id` задаёт
/// единственного читателя приватного события вместо обоих собеседников.
pub(crate) struct CallHistoryRecord {
    /// Идентификатор исходного звонка или приглашения.
    pub(crate) source_id: Uuid,
    /// Пользователь, инициировавший взаимодействие.
    pub(crate) caller_user_id: Uuid,
    /// Пользователь, которому было адресовано взаимодействие.
    pub(crate) recipient_user_id: Uuid,
    /// Автор системного события для хронологии диалога.
    pub(crate) sender_user_id: Uuid,
    /// Типизированное событие, сохраняемое в JSONB.
    pub(crate) event: DmCallEvent,
    /// Единственный читатель или None для общего события.
    pub(crate) visible_to_user_id: Option<Uuid>,
    /// Фактическое время завершения события.
    pub(crate) occurred_at: DateTime<Utc>,
}

/// Записывает событие один раз и сообщает только авторизованным получателям.
///
/// Возвращает ошибку хранилища, чтобы владелец voice-lifecycle мог её записать
/// в журнал, не отменяя уже произошедший звонок или отклонение приглашения.
pub(crate) async fn record_call_event(
    state: &AppState,
    record: CallHistoryRecord,
) -> anyhow::Result<()> {
    let CallHistoryRecord {
        source_id,
        caller_user_id,
        recipient_user_id,
        sender_user_id,
        event,
        visible_to_user_id,
        occurred_at,
    } = record;

    anyhow::ensure!(
        caller_user_id != recipient_user_id,
        "call history participants are identical"
    );
    anyhow::ensure!(
        [caller_user_id, recipient_user_id].contains(&sender_user_id),
        "call history sender is not a participant"
    );
    anyhow::ensure!(
        visible_to_user_id
            .is_none_or(|viewer| [caller_user_id, recipient_user_id].contains(&viewer)),
        "call history viewer is not a participant"
    );

    let _guard = state
        .contact_pair_guards
        .lock(&caller_user_id, &recipient_user_id)
        .await;
    let conversation = state
        .social_store
        .get_or_create_conversation(&caller_user_id, &recipient_user_id, occurred_at)
        .await?;

    let message = DmMessage {
        id: Uuid::new_v4(),
        conversation_id: conversation.id,
        seq: 0,
        sender_user_id,
        body: String::new(),
        image_id: None,
        call_event: Some(event),
        call_event_id: Some(source_id),
        visible_to_user_id,
        created_at: occurred_at,
        updated_at: occurred_at,
        deleted_at: None,
    };
    let proposed_message_id = message.id;
    let inserted = state.social_store.insert_dm_message(message).await?;
    if inserted.id != proposed_message_id {
        tracing::debug!(
            source_id = %source_id,
            existing_message_id = %inserted.id,
            "skipped duplicate call history realtime notification"
        );
        return Ok(());
    }
    let recipients = match visible_to_user_id {
        Some(user_id) => vec![user_id],
        None => vec![caller_user_id, recipient_user_id],
    };
    notify_social_changed(
        state,
        &recipients,
        SocialChangeReason::DirectMessages,
        Some(conversation.id),
    )
    .await;
    tracing::debug!(
        source_id = %source_id,
        message_id = %inserted.id,
        conversation_id = %conversation.id,
        recipient_count = recipients.len(),
        "persisted direct message call history event"
    );
    Ok(())
}
