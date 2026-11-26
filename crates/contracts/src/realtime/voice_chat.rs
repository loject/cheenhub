//! Контракты модуля realtime для присутствия в голосовом чате.

use serde::{Deserialize, Serialize};

use crate::server_tier::ServerLimits;

mod invitations;
mod multi_device;
mod video_stream;
pub use invitations::{
    CancelVoiceRoomInvite, ListVoiceRoomInviteCandidates, ListVoiceRoomInvites,
    RespondVoiceRoomInvite, SendVoiceRoomInvite, VoiceRoomInviteCandidate,
    VoiceRoomInviteCandidatesSnapshot, VoiceRoomInviteLifecycleEvent, VoiceRoomInviteResponse,
    VoiceRoomInviteSnapshot, VoiceRoomInviteStatus, VoiceRoomInvitesSnapshot,
};
pub use multi_device::{VoiceDeviceKind, VoicePresenceEvicted, VoicePresenceEvictionReason};
pub use video_stream::{StopVoiceVideoStream, VoiceVideoStreamEnded, VoiceVideoStreamSource};

/// Виды сообщений модуля присутствия в голосовом чате.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceChatKind {
    /// Присоединиться к одной комнате с поддержкой голоса.
    JoinVoiceRoom,
    /// Покинуть одну комнату с поддержкой голоса.
    LeaveVoiceRoom,
    /// Присоединиться к голосовому звонку личного диалога.
    JoinDirectMessageVoiceRoom,
    /// Покинуть голосовой звонок личного диалога.
    LeaveDirectMessageVoiceRoom,
    /// Начать личный звонок.
    StartDirectCall,
    /// Принять или отклонить входящий личный звонок.
    RespondDirectCall,
    /// Отменить исходящий личный звонок до ответа.
    CancelDirectCall,
    /// Завершить активный личный звонок.
    EndDirectCall,
    /// Загрузить актуальные личные звонки пользователя.
    ListDirectCalls,
    /// Снимок актуальных личных звонков пользователя.
    DirectCallsSnapshot,
    /// Адресное событие изменения состояния личного звонка.
    DirectCallLifecycleEvent,
    /// Запросить участников сервера, доступных для приглашения в текущую голосовую комнату.
    ListVoiceRoomInviteCandidates,
    /// Снимок участников, доступных для приглашения.
    VoiceRoomInviteCandidatesSnapshot,
    /// Пригласить участника сервера в голосовую комнату.
    SendVoiceRoomInvite,
    /// Принять или отклонить приглашение.
    RespondVoiceRoomInvite,
    /// Отменить отправленное приглашение.
    CancelVoiceRoomInvite,
    /// Запросить актуальные приглашения пользователя.
    ListVoiceRoomInvites,
    /// Снимок актуальных приглашений пользователя.
    VoiceRoomInvitesSnapshot,
    /// Адресное событие изменения приглашения.
    VoiceRoomInviteLifecycleEvent,
    /// Исключить одного участника из голосовой комнаты.
    KickVoiceMember,
    /// Загрузить снимки присутствия участников в активных голосовых комнатах для одного сервера.
    ListServerVoiceRooms,
    /// Загрузить активные голосовые звонки личных диалогов пользователя.
    ListDirectMessageVoiceRooms,
    /// Сообщить об остановке локального видеопотока в голосовой комнате.
    StopVideoStream,
    /// Выдать одноразовый grant для отдельной сессии отправки микрофона.
    IssueMicrophoneUplinkGrant,
    /// Одноразовый grant для отдельной сессии отправки микрофона выдан.
    MicrophoneUplinkGrantIssued,
    /// Привязать текущую realtime-сессию к отправке микрофона по grant.
    BindMicrophoneUplink,
    /// Текущая realtime-сессия привязана к отправке микрофона.
    MicrophoneUplinkBound,
    /// Снимки активных голосовых комнат для одного сервера.
    ServerVoiceRoomsSnapshot,
    /// Снимки активных голосовых звонков личных диалогов.
    DirectMessageVoiceRoomsSnapshot,
    /// Текущий снимок участников голосовой комнаты.
    VoiceRoomSnapshot,
    /// Событие изменения списка участников голосовой комнаты.
    ParticipantsChanged,
    /// Адресное уведомление об отключении одного голосового подключения другим устройством.
    VoicePresenceEvicted,
    /// Событие остановки видеопотока участника голосовой комнаты.
    VideoStreamEnded,
    /// Актуальный целевой битрейт Opus-аудио голосовых комнат сервера.
    ServerAudioBitrateUpdated,
    /// Опубликовать последнее измерение RTT участника до сервера.
    PublishNetworkQuality,
    /// Событие изменения RTT одного участника голосового общения.
    ParticipantNetworkQualityUpdated,
    /// Изменить явный выбор микрофона текущего голосового присутствия.
    SetMicrophoneState,
    /// Сообщить, что пользователь отключил или включил входящее воспроизведение.
    SetOutputState,
}

/// Полезная нагрузка запроса на присоединение к комнате с поддержкой голоса.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinVoiceRoom {
    /// Сохранённый выбор пользователя; отсутствие поля сохраняет поведение старых клиентов.
    #[serde(default = "microphone_enabled_by_default")]
    pub microphone_enabled: bool,
    /// Разрешение отключить другие голосовые подключения при конфликте.
    #[serde(default)]
    pub confirm_disconnect_other_devices: bool,
    /// Версия голосового протокола; ноль означает старый клиент.
    #[serde(default)]
    pub voice_protocol_version: u8,
    /// Отображаемый тип устройства; не участвует в авторизации.
    #[serde(default)]
    pub device_kind: VoiceDeviceKind,
    /// Идентификатор сервера.
    pub server_id: String,
    /// Идентификатор комнаты.
    pub room_id: String,
}

impl Default for JoinVoiceRoom {
    fn default() -> Self {
        Self {
            microphone_enabled: microphone_enabled_by_default(),
            confirm_disconnect_other_devices: false,
            voice_protocol_version: 0,
            device_kind: VoiceDeviceKind::Unknown,
            server_id: String::new(),
            room_id: String::new(),
        }
    }
}

/// Полезная нагрузка запроса на выход из комнаты с поддержкой голоса.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaveVoiceRoom {
    /// Идентификатор сервера.
    pub server_id: String,
    /// Идентификатор комнаты.
    pub room_id: String,
}

/// Запрос одноразового grant для отдельной сессии отправки микрофона.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueMicrophoneUplinkGrant {
    /// Идентификатор комнаты, в которой основная сессия уже присутствует.
    pub room_id: String,
}

/// Выданный одноразовый grant для отдельной сессии отправки микрофона.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicrophoneUplinkGrantIssued {
    /// Непредсказуемый UUID grant, который должен предъявить worker.
    pub grant: String,
    /// Идентификатор комнаты, к которой относится grant.
    pub room_id: String,
    /// Момент истечения grant в формате RFC3339.
    pub expires_at: String,
}

/// Запрос привязки текущей realtime-сессии к отправке микрофона.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindMicrophoneUplink {
    /// Одноразовый UUID grant, полученный основной realtime-сессией.
    pub grant: String,
}

/// Подтверждение привязки realtime-сессии к отправке микрофона.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicrophoneUplinkBound {
    /// Идентификатор комнаты, для которой разрешена отправка микрофона.
    pub room_id: String,
}

/// Полезная нагрузка запроса на присоединение к голосовому звонку личного диалога.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinDirectMessageVoiceRoom {
    /// Явный выбор микрофона до начала захвата; не зависит от VAD и PTT.
    #[serde(default = "microphone_enabled_by_default")]
    pub microphone_enabled: bool,
    /// Разрешение отключить другие голосовые подключения при конфликте.
    #[serde(default)]
    pub confirm_disconnect_other_devices: bool,
    /// Версия голосового протокола; ноль означает старый клиент.
    #[serde(default)]
    pub voice_protocol_version: u8,
    /// Отображаемый тип устройства; не участвует в авторизации.
    #[serde(default)]
    pub device_kind: VoiceDeviceKind,
    /// Идентификатор личного диалога.
    pub conversation_id: String,
}

impl Default for JoinDirectMessageVoiceRoom {
    fn default() -> Self {
        Self {
            microphone_enabled: microphone_enabled_by_default(),
            confirm_disconnect_other_devices: false,
            voice_protocol_version: 0,
            device_kind: VoiceDeviceKind::Unknown,
            conversation_id: String::new(),
        }
    }
}

/// Полезная нагрузка запроса на выход из голосового звонка личного диалога.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaveDirectMessageVoiceRoom {
    /// Идентификатор личного диалога.
    pub conversation_id: String,
}

/// Запрос на начало личного звонка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartDirectCall {
    /// Идентификатор личного диалога с вызываемым пользователем.
    pub conversation_id: String,
}

/// Ответ пользователя на входящий личный звонок.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectCallResponse {
    /// Принять звонок.
    Accept,
    /// Отклонить звонок.
    Decline,
}

/// Запрос на принятие или отклонение входящего личного звонка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RespondDirectCall {
    /// Идентификатор звонка.
    pub call_id: String,
    /// Решение вызываемого пользователя.
    pub response: DirectCallResponse,
}

/// Запрос на отмену исходящего личного звонка до ответа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelDirectCall {
    /// Идентификатор звонка.
    pub call_id: String,
}

/// Запрос на завершение активного личного звонка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndDirectCall {
    /// Идентификатор звонка.
    pub call_id: String,
}

/// Запрос актуальных личных звонков пользователя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDirectCalls;

/// Состояние личного звонка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectCallState {
    /// Инициатор ожидает ответа вызываемого пользователя.
    Ringing,
    /// Оба пользователя участвуют в звонке.
    Active,
    /// Звонок завершён.
    Ended,
}

/// Причина завершения личного звонка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectCallEndReason {
    /// Инициатор отменил звонок до ответа.
    Cancelled,
    /// Вызываемый пользователь отклонил звонок.
    Declined,
    /// Вызываемый пользователь не ответил за отведённое время.
    TimedOut,
    /// Один из участников завершил активный звонок.
    Ended,
}

/// Снимок состояния одного личного звонка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectCallSnapshot {
    /// Стабильный UUID звонка.
    pub call_id: String,
    /// Идентификатор личного диалога.
    pub conversation_id: String,
    /// Идентификатор пользователя, начавшего звонок.
    pub caller_user_id: String,
    /// Снимок имени пользователя, начавшего звонок.
    pub caller_nickname: String,
    /// Публичный URL изображения аватара инициатора, если он настроен.
    pub caller_avatar_url: Option<String>,
    /// Идентификатор вызываемого пользователя.
    pub callee_user_id: String,
    /// Снимок имени вызываемого пользователя.
    pub callee_nickname: String,
    /// Публичный URL изображения аватара вызываемого пользователя, если он настроен.
    pub callee_avatar_url: Option<String>,
    /// Текущее состояние звонка.
    pub state: DirectCallState,
    /// Момент начала звонка в формате RFC3339.
    pub started_at: String,
    /// Момент принятия звонка в формате RFC3339, если звонок был принят.
    pub answered_at: Option<String>,
    /// Момент завершения звонка в формате RFC3339, если звонок завершён.
    pub ended_at: Option<String>,
    /// Причина завершения звонка, если звонок завершён.
    pub end_reason: Option<DirectCallEndReason>,
}

/// Снимок актуальных личных звонков пользователя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectCallsSnapshot {
    /// Незавершённые личные звонки, доступные пользователю.
    pub calls: Vec<DirectCallSnapshot>,
}

/// Адресное событие изменения состояния личного звонка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectCallLifecycleEvent {
    /// Пользователь, которому предназначено событие.
    pub recipient_user_id: String,
    /// Актуальный снимок изменившегося звонка.
    pub call: DirectCallSnapshot,
}

/// Текущие участники одной голосовой комнаты.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRoomSnapshot {
    /// Идентификатор сервера.
    pub server_id: String,
    /// Идентификатор комнаты.
    pub room_id: String,
    /// Участники, присутствующие в комнате.
    pub participants: Vec<VoiceRoomParticipant>,
    /// UUID собственного подключения в ответе на join нового сервера.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_session_id: Option<String>,
    /// Целевой битрейт Opus-аудио сервера, когда снимок является ответом на вход.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_bitrate_bps: Option<u32>,
    /// Лимиты качества, актуальные на момент снимка. Отсутствие поля — старый сервер/DM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<ServerLimits>,
    /// Монотонная ревизия серверного качества; отсутствует у старых серверов и DM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_revision: Option<u64>,
}

/// Актуальный целевой битрейт Opus-аудио голосовых комнат сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerAudioBitrate {
    /// Идентификатор сервера.
    pub server_id: String,
    /// Целевой битрейт Opus-аудио в битах в секунду.
    pub audio_bitrate_bps: u32,
    /// Актуальные лимиты видео при изменении тарифа; отсутствуют в старых событиях.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<ServerLimits>,
    /// Монотонная ревизия серверного качества; отсутствует у старых серверов и DM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_revision: Option<u64>,
}

/// Публикация последнего RTT текущего клиента до сервера.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishVoiceNetworkQuality {
    /// Измеренное время туда-обратно в миллисекундах.
    pub rtt_ms: u32,
}

/// Тип голосовой цели, к которой относится сетевая метрика.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceNetworkTargetKind {
    /// Серверная голосовая комната.
    Server,
    /// Личный голосовой звонок.
    DirectMessage,
}

/// Актуальное измерение RTT одного участника голосового общения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParticipantNetworkQualityUpdated {
    /// UUID конкретного подключения; отсутствие поля означает старый сервер.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_id: String,
    /// Тип голосовой цели.
    pub target_kind: VoiceNetworkTargetKind,
    /// Маршрутный идентификатор сервера или личного диалога.
    pub server_id: String,
    /// Идентификатор комнаты или личного диалога.
    pub room_id: String,
    /// Идентификатор пользователя, выполнившего измерение.
    pub user_id: String,
    /// Измеренное время туда-обратно в миллисекундах.
    pub rtt_ms: u32,
}

/// Полезная нагрузка запроса на исключение участника из голосовой комнаты.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KickVoiceMember {
    /// Идентификатор сервера.
    pub server_id: String,
    /// Идентификатор комнаты.
    pub room_id: String,
    /// Идентификатор исключаемого пользователя.
    pub user_id: String,
}

/// Полезная нагрузка запроса на загрузку активных голосовых комнат одного сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListServerVoiceRooms {
    /// Идентификатор сервера.
    pub server_id: String,
}

/// Полезная нагрузка запроса на загрузку активных голосовых звонков личных диалогов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDirectMessageVoiceRooms;

/// Снимки активных голосовых комнат одного сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerVoiceRoomsSnapshot {
    /// Идентификатор сервера.
    pub server_id: String,
    /// Снимки голосовых комнат с активными участниками.
    pub rooms: Vec<VoiceRoomSnapshot>,
}

/// Снимки активных голосовых звонков личных диалогов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectMessageVoiceRoomsSnapshot {
    /// Снимки голосовых звонков личных диалогов с активными участниками.
    pub rooms: Vec<VoiceRoomSnapshot>,
}

/// Полезная нагрузка участника голосовой комнаты.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRoomParticipant {
    /// Разрешил ли пользователь свой микрофон; тишина и ошибки устройства не меняют выбор.
    #[serde(default = "microphone_enabled_by_default")]
    pub microphone_enabled: bool,
    /// Отключил ли пользователь входящее воспроизведение; старые клиенты считаются слышащими.
    #[serde(default)]
    pub output_muted: bool,
    /// UUID конкретного подключения; пустая строка у старого сервера.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_id: String,
    /// Максимальная версия голосового протокола, поддерживаемая подключением.
    #[serde(default = "legacy_voice_protocol_version")]
    pub voice_protocol_version: u8,
    /// Отображаемый тип устройства; неизвестный тип не препятствует участию.
    #[serde(default)]
    pub device_kind: VoiceDeviceKind,
    /// Стабильный идентификатор пользователя.
    pub user_id: String,
    /// Снимок имени пользователя.
    pub nickname: String,
    /// Публичный URL изображения аватара, если он настроен.
    pub avatar_url: Option<String>,
    /// Метка времени RFC3339, когда этот участник присоединился.
    pub joined_at: String,
}

/// Изменение явного выбора микрофона для присутствия отправляющего realtime-потока.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetVoiceMicrophoneState {
    /// UUID комнаты; запрос от предыдущей комнаты должен быть отклонён.
    pub room_id: String,
    /// Включён ли микрофон по выбору пользователя, независимо от VAD, PTT и capture-ошибок.
    pub microphone_enabled: bool,
}

/// Изменение состояния входящего воспроизведения для присутствия отправляющего realtime-потока.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetVoiceOutputState {
    /// UUID комнаты; запрос от предыдущей комнаты должен быть отклонён.
    pub room_id: String,
    /// Выключено ли входящее воспроизведение по выбору пользователя.
    pub output_muted: bool,
}

fn microphone_enabled_by_default() -> bool {
    true
}

fn legacy_voice_protocol_version() -> u8 {
    3
}
