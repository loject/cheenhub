//! Общие контракты realtime WebTransport.

mod control;
mod envelope;
mod network;
mod server;
mod server_layout;

pub use server_layout::ServerLayoutKind;
mod social;
mod text_chat;
mod typing;
mod voice_chat;

pub use control::{
    Authenticate, Authenticated, ControlAck, ControlKind, ControlText, Rejected, RejectionCode,
};
pub use envelope::{RealtimeEnvelope, RealtimeKind, RealtimeModule};
pub use network::{NetworkKind, Ping, Pong};
pub use server::{
    AssignServerMemberRole, AuthorRolesChanged, KickServerInviteMember, KickServerMember,
    ListServerInvites, ListServerMembers, ListServerRoles, RevokeServerInvite,
    RevokeServerMemberRole, SaveServerRoles, ServerInviteJoinedMember, ServerInviteLink,
    ServerInviteList, ServerInviteMemberKicked, ServerInviteRevoked, ServerKind, ServerMemberEntry,
    ServerMemberKicked, ServerMemberList, ServerMemberRoleAssigned, ServerMemberRoleRevoked,
    ServerRoleDraft, ServerRoleEntry, ServerRoleKind, ServerRoleList, ServerRolePermission,
    ServerRoleSummary, ServerRolesSaved, ServerTierChanged, ServerTierWatch,
};
pub use social::{
    ConversationReadCheckpoint, DirectMessageConversationOpened, DirectMessageConversations,
    DirectMessageCreated, DirectMessageHistory, DirectMessageImageLoaded,
    DirectMessageTypingChanged, DirectMessageTypingSnapshot, DirectMessageTypingSnapshotRequest,
    EditDirectMessage, EditDirectMessageAccepted, ListDirectMessageConversations,
    ListSocialEntries, LoadDirectMessageHistory, LoadDirectMessageImage, MarkDirectMessageRead,
    MarkDirectMessageReadAccepted, OpenDirectMessageConversation, PresenceChanged,
    SendDirectMessage, SendDirectMessageAccepted, SocialChangeReason, SocialChanged, SocialEntries,
    SocialKind, SocialListEntrySummary, SocialReady, StartDirectMessageTyping,
    StopDirectMessageTyping, SubscribeSocial, UploadDirectMessageImage,
    UploadDirectMessageImageAccepted,
};
pub use text_chat::{
    AuthorRolesResolved, ChatImageLoadedResponse, ChatImageUploadResponse, DeleteMessage,
    DeleteMessageAccepted, EditMessage, EditMessageAccepted, ListPinnedMessages, LoadChatImage,
    LoadRoomHistory, MessageDeletedPayload, PinMessage, PinMessageAccepted, PinnedMessages,
    PinnedTextMessage, ResolveAuthorRoles, RoomHistory, SendMessage, SendMessageAccepted,
    StartTyping, StopTyping, TextChatImageAttachment, TextChatKind, TextChatMessage, TextChatReply,
    TypingChanged, TypingSnapshot, TypingSnapshotRequest, UnpinMessage, UnpinMessageAccepted,
    UploadChatImage,
};
pub use typing::TypingAuthor;
pub use voice_chat::{
    BindMicrophoneUplink, CancelDirectCall, CancelVoiceRoomInvite, DirectCallEndReason,
    DirectCallLifecycleEvent, DirectCallResponse, DirectCallSnapshot, DirectCallState,
    DirectCallsSnapshot, DirectMessageVoiceRoomsSnapshot, EndDirectCall,
    IssueMicrophoneUplinkGrant, JoinDirectMessageVoiceRoom, JoinVoiceRoom, KickVoiceMember,
    LeaveDirectMessageVoiceRoom, LeaveVoiceRoom, ListDirectCalls, ListDirectMessageVoiceRooms,
    ListServerVoiceRooms, ListVoiceRoomInviteCandidates, ListVoiceRoomInvites,
    MicrophoneUplinkBound, MicrophoneUplinkGrantIssued, ParticipantNetworkQualityUpdated,
    PublishVoiceNetworkQuality, RespondDirectCall, RespondVoiceRoomInvite, SendVoiceRoomInvite,
    ServerAudioBitrate, ServerVoiceRoomsSnapshot, SetVoiceMicrophoneState, SetVoiceOutputState,
    StartDirectCall, StopVoiceVideoStream, VoiceChatKind, VoiceDeviceKind, VoiceNetworkTargetKind,
    VoicePresenceEvicted, VoicePresenceEvictionReason, VoiceRoomInviteCandidate,
    VoiceRoomInviteCandidatesSnapshot, VoiceRoomInviteLifecycleEvent, VoiceRoomInviteResponse,
    VoiceRoomInviteSnapshot, VoiceRoomInviteStatus, VoiceRoomInvitesSnapshot, VoiceRoomParticipant,
    VoiceRoomSnapshot, VoiceVideoStreamEnded, VoiceVideoStreamSource,
};

#[cfg(test)]
mod tests;
