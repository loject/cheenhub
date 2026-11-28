//! Роутер модуля realtime.

use cheenhub_contracts::realtime::{RealtimeEnvelope, RealtimeModule, RejectionCode};
use cheenhub_contracts::rest::AuthUser;
use uuid::Uuid;

use crate::features::{server_layout, servers, social, text_chat, typing, voice_chat};
use crate::state::AppState;

use super::protocol::send_rejection;
use super::sink::EnvelopeSink;
use super::{control, network};

/// Отправляет конверт realtime в владеющий им модуль.
pub(crate) async fn dispatch(
    state: &AppState,
    user: &AuthUser,
    user_id: &Uuid,
    stream_id: Uuid,
    session_id: Uuid,
    send: &EnvelopeSink,
    envelope: RealtimeEnvelope,
) -> anyhow::Result<()> {
    match envelope.module {
        RealtimeModule::Control => control::handle(state, send, envelope).await,
        RealtimeModule::Network => network::handle(state, send, envelope).await,
        RealtimeModule::Server => {
            servers::realtime::handle(state, user_id, stream_id, send, envelope).await
        }
        RealtimeModule::ServerLayout => {
            server_layout::realtime::handle(user_id, send, envelope).await
        }
        RealtimeModule::Social => {
            social::realtime::handle(state, user, user_id, stream_id, send, envelope).await
        }
        RealtimeModule::TextChat => {
            text_chat::realtime::handle(state, user, user_id, stream_id, send, envelope).await
        }
        RealtimeModule::VoiceChat => {
            voice_chat::realtime::handle(
                state, user, user_id, stream_id, session_id, send, envelope,
            )
            .await
        }
    }
}

/// Выполняет специфичную для модуля очистку после закрытия надежного потока.
pub(crate) async fn cleanup_stream(state: &AppState, module: RealtimeModule, stream_id: Uuid) {
    match module {
        RealtimeModule::VoiceChat => {
            voice_chat::application::disconnect_realtime_stream(state, stream_id).await;
        }
        // Набор сообщения может идти и по потоку чата, и по потоку social,
        // поэтому очистка одинакова для обоих модулей.
        RealtimeModule::Social | RealtimeModule::TextChat => {
            typing::disconnect_realtime_stream(state, stream_id).await;
        }
        RealtimeModule::Control
        | RealtimeModule::Network
        | RealtimeModule::Server
        | RealtimeModule::ServerLayout => {}
    }
}

/// Отклоняет сообщение надежного потока, если оно меняет владельца модуля.
pub(crate) async fn reject_module_change(
    send: &EnvelopeSink,
    envelope: &RealtimeEnvelope,
) -> anyhow::Result<()> {
    send_rejection(
        send,
        envelope.request_id,
        RejectionCode::BadRequest,
        "Reliable stream already belongs to another realtime module.",
    )
    .await
}
