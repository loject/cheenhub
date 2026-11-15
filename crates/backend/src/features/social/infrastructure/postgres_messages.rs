//! Атомарная вставка обычных сообщений и системных событий звонков.

use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, IntoActiveModel, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait, sea_query::LockType,
};

use super::entities::{dm_conversations, dm_messages};
use super::postgres_read_state::increment_unread;
use crate::features::social::domain::DmMessage;

/// Записывает сообщение и обновляет непрочитанные с защитой от повторных событий.
pub(super) async fn insert_dm_message(
    database: &DatabaseConnection,
    message: DmMessage,
) -> anyhow::Result<DmMessage> {
    let transaction = database.begin().await?;
    let conversation = dm_conversations::Entity::find_by_id(message.conversation_id)
        .lock(LockType::Update)
        .one(&transaction)
        .await?
        .ok_or_else(|| anyhow::anyhow!("dm conversation was not found for message insert"))?;
    if let Some(call_event_id) = message.call_event_id
        && let Some(previous) = dm_messages::Entity::find()
            .filter(dm_messages::Column::CallEventId.eq(call_event_id))
            .one(&transaction)
            .await?
    {
        transaction.commit().await?;
        return Ok(previous.into());
    }
    let next_seq = dm_messages::Entity::find()
        .filter(dm_messages::Column::ConversationId.eq(message.conversation_id))
        .order_by_desc(dm_messages::Column::Seq)
        .one(&transaction)
        .await?
        .map(|row| row.seq + 1)
        .unwrap_or(1);
    let recipient_user_id = if conversation.user_low_id == message.sender_user_id {
        conversation.user_high_id
    } else {
        conversation.user_low_id
    };
    let counts_as_unread = message.unread_for(&recipient_user_id);
    let call_event = message
        .call_event
        .as_ref()
        .map(serde_json::to_value)
        .transpose()?;
    let inserted = dm_messages::ActiveModel {
        id: Set(message.id),
        conversation_id: Set(message.conversation_id),
        seq: Set(next_seq),
        sender_user_id: Set(message.sender_user_id),
        body: Set(message.body),
        image_id: Set(message.image_id),
        call_event: Set(call_event),
        counts_as_unread: Set(counts_as_unread),
        call_event_id: Set(message.call_event_id),
        visible_to_user_id: Set(message.visible_to_user_id),
        created_at: Set(message.created_at),
        updated_at: Set(message.updated_at),
        deleted_at: Set(message.deleted_at),
    }
    .insert(&transaction)
    .await?;
    if message.visible_to_user_id.is_none() {
        let mut active = conversation.into_active_model();
        active.updated_at = Set(inserted.created_at);
        active.update(&transaction).await?;
    }
    if counts_as_unread {
        increment_unread(
            &transaction,
            &inserted.conversation_id,
            &recipient_user_id,
            inserted.created_at,
        )
        .await?;
    }
    transaction.commit().await?;
    Ok(inserted.into())
}
