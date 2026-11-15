//! Преобразование завершённых voice-lifecycle событий в историю social.
//!
//! Voice-код решает, что произошло, social-код сохраняет и сообщает об этом.

use cheenhub_contracts::realtime::{DirectCallEndReason, VoiceRoomInviteStatus};
use cheenhub_contracts::rest::DmCallEvent;
use chrono::{DateTime, Utc};

use crate::features::social::{self, CallHistoryRecord};
use crate::features::voice_chat::infrastructure::{DirectCall, VoiceRoomInvite};
use crate::state::AppState;

/// Сохраняет результат личного звонка без влияния ошибок истории на voice-lifecycle.
pub(super) async fn record_direct_call_event(
    state: &AppState,
    call: &DirectCall,
    reason: DirectCallEndReason,
    occurred_at: DateTime<Utc>,
) {
    let (sender_user_id, event, visible_to_user_id) = match reason {
        DirectCallEndReason::TimedOut => (
            call.caller_user_id,
            DmCallEvent::DirectMissed,
            Some(call.callee_user_id),
        ),
        DirectCallEndReason::Declined => (call.callee_user_id, DmCallEvent::DirectDeclined, None),
        DirectCallEndReason::Cancelled => (call.caller_user_id, DmCallEvent::DirectCancelled, None),
        DirectCallEndReason::Ended => {
            let duration_seconds = call
                .answered_at
                .map(|start| (occurred_at - start).num_seconds().max(0) as u64)
                .unwrap_or(0);
            (
                call.caller_user_id,
                DmCallEvent::DirectEnded { duration_seconds },
                None,
            )
        }
    };
    if let Err(error) = social::record_call_event(
        state,
        CallHistoryRecord {
            source_id: call.id,
            caller_user_id: call.caller_user_id,
            recipient_user_id: call.callee_user_id,
            sender_user_id,
            event,
            visible_to_user_id,
            occurred_at,
        },
    )
    .await
    {
        tracing::warn!(call_id = %call.id, %error, "failed to persist direct call history");
    }
}

/// Сохраняет только терминальные приглашения, не создавая запись на принятие.
pub(super) async fn record_room_invite_event(state: &AppState, invite: &VoiceRoomInvite) {
    let (sender_user_id, event, visible_to_user_id) = match invite.status {
        VoiceRoomInviteStatus::Pending | VoiceRoomInviteStatus::Accepted => return,
        VoiceRoomInviteStatus::Expired => (
            invite.caller_user_id,
            DmCallEvent::RoomInviteMissed {
                server_name: invite.server_name.clone(),
                room_name: invite.room_name.clone(),
            },
            Some(invite.recipient_user_id),
        ),
        VoiceRoomInviteStatus::Declined => (
            invite.recipient_user_id,
            DmCallEvent::RoomInviteDeclined {
                server_name: invite.server_name.clone(),
                room_name: invite.room_name.clone(),
            },
            None,
        ),
        VoiceRoomInviteStatus::Cancelled => (
            invite.caller_user_id,
            DmCallEvent::RoomInviteCancelled {
                server_name: invite.server_name.clone(),
                room_name: invite.room_name.clone(),
            },
            None,
        ),
    };
    if let Err(error) = social::record_call_event(
        state,
        CallHistoryRecord {
            source_id: invite.id,
            caller_user_id: invite.caller_user_id,
            recipient_user_id: invite.recipient_user_id,
            sender_user_id,
            event,
            visible_to_user_id,
            occurred_at: invite.resolved_at.unwrap_or_else(Utc::now),
        },
    )
    .await
    {
        tracing::warn!(invite_id = %invite.id, %error, "failed to persist voice room invitation history");
    }
}
