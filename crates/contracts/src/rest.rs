//! Общие контракты REST API.

pub mod auth;
pub mod browser_desktop_auth;
pub mod desktop_oauth;
pub mod error;
pub mod host_settings;
pub mod privacy;
pub mod push_notifications;
pub mod server_subscriptions;
pub mod servers;
pub mod social;

pub use auth::{
    AccountDeletionResponse, AccountRestoreRequest, ActiveSession, ActiveSessionsResponse,
    AuthResponse, AuthUser, AuthVerificationKey, ChangeCurrentUserPasswordRequest,
    GoogleNativeAuthCompleteRequest, GoogleNativeAuthStartResponse, LinkedAccount,
    LinkedAccountsResponse, LoginRequest, LogoutRequest, OAuthCompleteRequest,
    OAuthCompleteResponse, OAuthFlow, OAuthProvider, OAuthRegistrationRequest, OAuthStartRequest,
    OAuthStartResponse, PasswordResetConfirmRequest, PasswordResetRequest, RefreshRequest,
    RegisterRequest, SessionClientInfo, SessionDeviceKind, UnlinkProviderRequest,
    UpdateCurrentUserRequest,
};
pub use browser_desktop_auth::{
    BrowserDesktopAuthDetailsResponse, BrowserDesktopAuthPollResponse, BrowserDesktopAuthRequest,
    BrowserDesktopAuthStartResponse,
};
pub use desktop_oauth::{
    GoogleDesktopAuthPollResponse, GoogleDesktopAuthRequest, GoogleDesktopAuthStartResponse,
};
pub use error::ApiError;
pub use host_settings::{
    EmailTransport, GmailConnectionStartResponse, GrantHostOwnerRequest, HOST_USERS_PAGE_SIZE,
    HostAccessResponse, HostCpuMetrics, HostDiskMetrics, HostEmailSettingsResponse, HostLogEntry,
    HostLogLevel, HostLogSettingsResponse, HostLogStreamMessage, HostMemoryMetrics,
    HostMessagesPerMinuteSample, HostMetricsResponse, HostMetricsSample, HostNetworkMetrics,
    HostNetworkScope, HostOwnerSummary, HostOwnersResponse, HostRegistrationSettingsResponse,
    HostStatsResponse, HostUserSummary, HostUsersResponse, HostVoiceActivityHistoryResponse,
    HostVoiceActivityResponse, HostVoiceActivitySample, UpdateHostEmailSettingsRequest,
    UpdateHostLogSettingsRequest, UpdateHostRegistrationSettingsRequest,
};
pub use privacy::{
    BlockedUserSummary, DirectMessageAudience, DmBlockStatus, IncomingContactAudience,
    ListBlockedUsersResponse, UserPrivacySettings,
};
pub use push_notifications::{PushPlatform, UpsertPushInstallationRequest};
pub use server_subscriptions::CreateServerSubscriptionRequest;
pub use servers::{
    AcceptServerInviteResponse, CreateServerInviteRequest, CreateServerInviteResponse,
    CreateServerRequest, CreateServerResponse, CreateServerRoomRequest, CreateServerRoomResponse,
    DeleteServerInviteResponse, ListServerRoomsResponse, ListServersResponse,
    ServerInviteInfoResponse, ServerInviteLinksResponse, ServerInviteSummary, ServerOwnInviteLink,
    ServerRoomKind, ServerRoomSummary, ServerRoomWriteAccess, ServerRoomWriteAccessMode,
    ServerSummary, ServerSystemAccountResponse, ServerVoiceSettings, UpdateServerAvatarResponse,
    UpdateServerRequest, UpdateServerResponse, UpdateServerRoomRequest, UpdateServerRoomResponse,
    UpdateServerSystemAccountRequest,
};
pub use social::{
    DmCallEvent, DmConversationSummary, DmImageAttachmentSummary, DmLastMessageSummary,
    DmMessageDeliveryStatus, DmMessageSummary, EditDmMessageRequest, EditDmMessageResponse,
    FriendRequestStatus, FriendRequestSummary, FriendSummary, ListDmConversationsResponse,
    ListDmMessagesResponse, ListFriendRequestsResponse, ListFriendsQuery, ListFriendsResponse,
    MarkDmConversationReadRequest, MarkDmConversationReadResponse, OpenDmConversationRequest,
    OpenDmConversationResponse, SearchUsersResponse, SendDmMessageRequest, SendDmMessageResponse,
    SendFriendRequestRequest, SendFriendRequestResponse, UploadDmImageResponse, UserRelationStatus,
    UserSearchResult,
};

#[cfg(test)]
mod tests;
