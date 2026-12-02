//! Атомарное сохранение сообщения и проверка оригинала ответа.

use super::*;

pub(super) async fn insert_text_message(
    database: &DatabaseConnection,
    message: TextMessage,
) -> anyhow::Result<bool> {
    let txn = database.begin().await?;
    if let Some(original_id) = message.reply_to_message_id {
        // Блокировка согласована с soft delete и удерживается до сохранения ответа.
        let original = text_messages::Entity::find_by_id(original_id)
            .filter(text_messages::Column::ServerId.eq(message.server_id))
            .filter(text_messages::Column::RoomId.eq(message.room_id))
            .filter(text_messages::Column::DeletedAt.is_null())
            .lock_exclusive()
            .one(&txn)
            .await?;
        if original.is_none() {
            txn.rollback().await?;
            return Ok(false);
        }
    }
    text_messages::ActiveModel {
        id: Set(message.id),
        server_id: Set(message.server_id),
        room_id: Set(message.room_id),
        author_user_id: Set(message.author_user_id),
        author_nickname: Set(message.author_nickname),
        body: Set(message.body),
        reply_to_message_id: Set(message.reply_to_message_id),
        created_at: Set(message.created_at),
        edited_at: Set(message.edited_at),
        deleted_at: Set(None),
        deleted_by_user_id: Set(None),
    }
    .insert(&txn)
    .await?;

    let attachment_ids = message
        .attachments
        .iter()
        .map(|attachment| attachment.id)
        .collect::<Vec<_>>();
    if !attachment_ids.is_empty() {
        text_chat_attachments::Entity::update_many()
            .col_expr(
                text_chat_attachments::Column::MessageId,
                sea_orm::sea_query::Expr::value(message.id),
            )
            .filter(text_chat_attachments::Column::Id.is_in(attachment_ids))
            .exec(&txn)
            .await?;
    }
    txn.commit().await?;
    Ok(true)
}
