//! Сценарии приложения для друзей и личных сообщений.

mod attachments;
mod call_history;
mod direct_messages;
mod friend_list;
mod friendship_policy;
mod privacy;
mod social_list;

use cheenhub_contracts::realtime::SocialChangeReason;
use cheenhub_contracts::rest::{
    ListFriendRequestsResponse, SearchUsersResponse, SendFriendRequestRequest,
    SendFriendRequestResponse, UserSearchResult,
};
use uuid::Uuid;

use crate::features::auth::application::{auth_user, require_current_user};
use crate::features::push_notifications::FriendRequestPush;
use crate::features::social::domain::FriendshipStatus;
use crate::features::social::error::SocialError;
use crate::features::social::realtime::notify_social_changed;
use crate::features::social::support::{
    ensure_user_active, ensure_user_exists, map_auth_error, parse_id, request_response,
    request_summary,
};
use crate::state::AppState;

pub(super) use friendship_policy::relation_statuses;

pub(crate) use attachments::{
    attachment_summaries_by_conversation, attachment_summary, dm_image, upload_dm_image,
};
pub(crate) use call_history::{CallHistoryRecord, record_call_event};
pub(crate) use direct_messages::{
    edit_dm_message, list_dm_conversations, list_dm_messages, mark_dm_conversation_read,
    open_dm_conversation, send_dm_message,
};
pub(crate) use friend_list::list_friends;
pub(crate) use privacy::{
    block_statuses_for_peers, block_user, ensure_incoming_call_allowed, ensure_incoming_dm_allowed,
    ensure_incoming_room_invite_allowed, ensure_not_blocked, get_privacy_settings,
    list_blocked_users, unblock_user, update_privacy_settings,
};
pub(crate) use social_list::list_social_entries;

const USER_SEARCH_LIMIT: u64 = 20;

/// Доступ voice-функции к личному диалогу без раскрытия доменной модели social.
#[derive(Debug, Clone)]
pub(crate) struct DirectMessageVoiceAccess {
    /// Идентификатор личного диалога.
    pub(crate) conversation_id: Uuid,
    /// Второй участник, правила входящих звонков которого нужно проверить.
    pub(crate) peer_user_id: Uuid,
}

/// Проверяет доступ пользователя к голосовому звонку личного диалога.
pub(crate) async fn direct_message_voice_access(
    state: &AppState,
    user_id: &Uuid,
    conversation_id: &Uuid,
) -> Result<DirectMessageVoiceAccess, SocialError> {
    let conversation = state
        .social_store
        .conversation_by_id(conversation_id)
        .await
        .map_err(SocialError::Internal)?
        .ok_or_else(|| SocialError::NotFound("Диалог не найден.".to_owned()))?;
    if conversation.user_low_id != *user_id && conversation.user_high_id != *user_id {
        tracing::warn!(
            conversation_id = %conversation.id,
            user_id = %user_id,
            "rejected direct message voice access for non-participant"
        );
        return Err(SocialError::NotFound("Диалог не найден.".to_owned()));
    }

    let friend_user_id = if conversation.user_low_id == *user_id {
        conversation.user_high_id
    } else {
        conversation.user_low_id
    };
    ensure_user_active(state, &friend_user_id).await?;
    ensure_not_blocked(state, user_id, &friend_user_id).await?;
    Ok(DirectMessageVoiceAccess {
        conversation_id: conversation.id,
        peer_user_id: friend_user_id,
    })
}

/// Возвращает доступные пользователю личные диалоги для списка активных voice-звонков.
pub(crate) async fn direct_message_voice_accesses_for_user(
    state: &AppState,
    user_id: &Uuid,
) -> Result<Vec<DirectMessageVoiceAccess>, SocialError> {
    let conversations = state
        .social_store
        .conversations_for_user(user_id)
        .await
        .map_err(SocialError::Internal)?;
    let mut access = Vec::new();
    for conversation in conversations {
        let friend_user_id = if conversation.user_low_id == *user_id {
            conversation.user_high_id
        } else {
            conversation.user_low_id
        };
        if !privacy::users_blocked(state, user_id, &friend_user_id).await? {
            access.push(DirectMessageVoiceAccess {
                conversation_id: conversation.id,
                peer_user_id: friend_user_id,
            });
        }
    }
    Ok(access)
}

/// Возвращает участников личного диалога для fanout voice-событий.
pub(crate) async fn direct_message_voice_user_ids(
    state: &AppState,
    conversation_id: &Uuid,
) -> Result<Vec<Uuid>, SocialError> {
    let Some(conversation) = state
        .social_store
        .conversation_by_id(conversation_id)
        .await
        .map_err(SocialError::Internal)?
    else {
        return Ok(Vec::new());
    };
    if !privacy::users_blocked(state, &conversation.user_low_id, &conversation.user_high_id).await?
    {
        Ok(vec![conversation.user_low_id, conversation.user_high_id])
    } else {
        Ok(Vec::new())
    }
}

/// Ищет пользователей по никнейму через auth-хранилище.
pub(crate) async fn search_users(
    state: &AppState,
    access_token: &str,
    query: Option<String>,
) -> Result<SearchUsersResponse, SocialError> {
    let (current_user, _) = require_current_user(state, access_token)
        .await
        .map_err(map_auth_error)?;
    let query = query.unwrap_or_default();
    let query = query.trim();
    if query.len() < 2 {
        return Ok(SearchUsersResponse { users: Vec::new() });
    }

    let users = state
        .auth_store
        .search_users_by_nickname(query, USER_SEARCH_LIMIT)
        .await
        .map_err(SocialError::Internal)?;
    let candidates = users
        .iter()
        .map(|user| user.id)
        .filter(|user_id| *user_id != current_user.id)
        .collect::<Vec<_>>();
    let relations = relation_statuses(state, &current_user.id, &candidates).await?;

    let mut results = Vec::with_capacity(candidates.len());
    for user in users.iter().filter(|user| user.id != current_user.id) {
        let relation = relations.get(&user.id).copied();
        let user = auth_user(state, user);
        results.push(UserSearchResult {
            id: user.id,
            nickname: user.nickname,
            avatar_url: user.avatar_url,
            relation,
        });
    }

    Ok(SearchUsersResponse { users: results })
}

/// Возвращает входящие заявки.
pub(crate) async fn list_incoming_requests(
    state: &AppState,
    access_token: &str,
) -> Result<ListFriendRequestsResponse, SocialError> {
    let (current_user, _) = require_current_user(state, access_token)
        .await
        .map_err(map_auth_error)?;
    let requests = state
        .social_store
        .incoming_requests(&current_user.id)
        .await
        .map_err(SocialError::Internal)?;
    request_response(state, requests).await
}

/// Возвращает исходящие заявки.
pub(crate) async fn list_outgoing_requests(
    state: &AppState,
    access_token: &str,
) -> Result<ListFriendRequestsResponse, SocialError> {
    let (current_user, _) = require_current_user(state, access_token)
        .await
        .map_err(map_auth_error)?;
    let requests = state
        .social_store
        .outgoing_requests(&current_user.id)
        .await
        .map_err(SocialError::Internal)?;
    request_response(state, requests).await
}

/// Отправляет заявку в друзья.
pub(crate) async fn send_friend_request(
    state: &AppState,
    access_token: &str,
    request: SendFriendRequestRequest,
) -> Result<SendFriendRequestResponse, SocialError> {
    let (current_user, _) = require_current_user(state, access_token)
        .await
        .map_err(map_auth_error)?;
    let recipient_user_id = parse_id(&request.recipient_user_id, "Пользователь не найден.")?;
    if recipient_user_id == current_user.id {
        return Err(SocialError::BadRequest(
            "Нельзя отправить заявку самому себе.".to_owned(),
        ));
    }
    ensure_user_exists(state, &recipient_user_id).await?;
    ensure_user_active(state, &recipient_user_id).await?;
    let _contact_guard = state
        .contact_pair_guards
        .lock(&current_user.id, &recipient_user_id)
        .await;
    ensure_not_blocked(state, &current_user.id, &recipient_user_id).await?;

    if let Some(existing) = state
        .social_store
        .friendship_between(&current_user.id, &recipient_user_id)
        .await
        .map_err(SocialError::Internal)?
    {
        match existing.status {
            FriendshipStatus::Pending => {
                return Err(SocialError::Conflict(
                    "Заявка уже ожидает ответ.".to_owned(),
                ));
            }
            FriendshipStatus::Accepted => {
                return Err(SocialError::Conflict(
                    "Пользователь уже в друзьях.".to_owned(),
                ));
            }
            FriendshipStatus::Declined | FriendshipStatus::Cancelled => {}
        }
    }

    tracing::info!(
        requester_user_id = %current_user.id,
        recipient_user_id = %recipient_user_id,
        "sending friend request"
    );
    let friendship = state
        .social_store
        .upsert_friend_request(&current_user.id, &recipient_user_id, chrono::Utc::now())
        .await
        .map_err(SocialError::Internal)?;
    notify_social_changed(
        state,
        &[current_user.id, recipient_user_id],
        SocialChangeReason::Friends,
        None,
    )
    .await;
    let push_payload = FriendRequestPush::new(
        friendship.id,
        current_user.id,
        &current_user.nickname,
        friendship.updated_at,
    );
    match state
        .push_notifications
        .enqueue_friend_request(recipient_user_id, push_payload)
        .await
    {
        Ok(enqueued) => tracing::debug!(
            request_id = %friendship.id,
            requester_user_id = %current_user.id,
            recipient_user_id = %recipient_user_id,
            installation_count = enqueued,
            "queued friend request push deliveries"
        ),
        Err(error) => tracing::warn!(
            %error,
            request_id = %friendship.id,
            requester_user_id = %current_user.id,
            recipient_user_id = %recipient_user_id,
            "failed to queue friend request push deliveries"
        ),
    }
    Ok(SendFriendRequestResponse {
        request: request_summary(state, friendship).await?,
    })
}

/// Принимает входящую заявку.
pub(crate) async fn accept_friend_request(
    state: &AppState,
    access_token: &str,
    request_id: String,
) -> Result<SendFriendRequestResponse, SocialError> {
    change_request_status(
        state,
        access_token,
        request_id,
        FriendshipStatus::Accepted,
        RequestActor::Recipient,
    )
    .await
}

/// Отклоняет входящую заявку.
pub(crate) async fn decline_friend_request(
    state: &AppState,
    access_token: &str,
    request_id: String,
) -> Result<SendFriendRequestResponse, SocialError> {
    change_request_status(
        state,
        access_token,
        request_id,
        FriendshipStatus::Declined,
        RequestActor::Recipient,
    )
    .await
}

/// Отменяет исходящую заявку.
pub(crate) async fn cancel_friend_request(
    state: &AppState,
    access_token: &str,
    request_id: String,
) -> Result<SendFriendRequestResponse, SocialError> {
    change_request_status(
        state,
        access_token,
        request_id,
        FriendshipStatus::Cancelled,
        RequestActor::Requester,
    )
    .await
}

/// Удаляет друга.
pub(crate) async fn delete_friend(
    state: &AppState,
    access_token: &str,
    friend_user_id: String,
) -> Result<(), SocialError> {
    let (current_user, _) = require_current_user(state, access_token)
        .await
        .map_err(map_auth_error)?;
    let friend_user_id = parse_id(&friend_user_id, "Пользователь не найден.")?;
    let friendship = state
        .social_store
        .friendship_between(&current_user.id, &friend_user_id)
        .await
        .map_err(SocialError::Internal)?
        .ok_or_else(|| SocialError::NotFound("Дружба не найдена.".to_owned()))?;
    if friendship.status != FriendshipStatus::Accepted {
        return Err(SocialError::NotFound("Дружба не найдена.".to_owned()));
    }

    state
        .social_store
        .update_friendship_status(
            &friendship.id,
            FriendshipStatus::Cancelled,
            chrono::Utc::now(),
        )
        .await
        .map_err(SocialError::Internal)?;
    notify_social_changed(
        state,
        &[current_user.id, friend_user_id],
        SocialChangeReason::Friends,
        None,
    )
    .await;
    tracing::info!(user_id = %current_user.id, friend_user_id = %friend_user_id, "removed friend");
    Ok(())
}

#[derive(Clone, Copy)]
enum RequestActor {
    Requester,
    Recipient,
}

async fn change_request_status(
    state: &AppState,
    access_token: &str,
    request_id: String,
    next_status: FriendshipStatus,
    actor: RequestActor,
) -> Result<SendFriendRequestResponse, SocialError> {
    let (current_user, _) = require_current_user(state, access_token)
        .await
        .map_err(map_auth_error)?;
    let request_id = parse_id(&request_id, "Заявка не найдена.")?;
    let friendship = state
        .social_store
        .friendship_by_id(&request_id)
        .await
        .map_err(SocialError::Internal)?
        .ok_or_else(|| SocialError::NotFound("Заявка не найдена.".to_owned()))?;
    if friendship.status != FriendshipStatus::Pending {
        return Err(SocialError::BadRequest(
            "Эта заявка уже обработана.".to_owned(),
        ));
    }
    let allowed = match actor {
        RequestActor::Requester => friendship.requester_user_id == current_user.id,
        RequestActor::Recipient => friendship.recipient_user_id == current_user.id,
    };
    if !allowed {
        return Err(SocialError::NotFound("Заявка не найдена.".to_owned()));
    }

    let _contact_guard = if next_status == FriendshipStatus::Accepted {
        Some(
            state
                .contact_pair_guards
                .lock(&friendship.requester_user_id, &friendship.recipient_user_id)
                .await,
        )
    } else {
        None
    };
    if next_status == FriendshipStatus::Accepted {
        ensure_user_active(state, &friendship.requester_user_id).await?;
        ensure_not_blocked(
            state,
            &friendship.requester_user_id,
            &friendship.recipient_user_id,
        )
        .await?;
    }

    let updated = state
        .social_store
        .update_friendship_status(&friendship.id, next_status, chrono::Utc::now())
        .await
        .map_err(SocialError::Internal)?
        .ok_or_else(|| SocialError::NotFound("Заявка не найдена.".to_owned()))?;
    notify_social_changed(
        state,
        &[friendship.requester_user_id, friendship.recipient_user_id],
        SocialChangeReason::Friends,
        None,
    )
    .await;
    Ok(SendFriendRequestResponse {
        request: request_summary(state, updated).await?,
    })
}

#[cfg(test)]
mod tests;
