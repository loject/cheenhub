//! Состояние и зависимости для создания контекста голосового подключения.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use cheenhub_contracts::realtime::{VoicePresenceEvicted, VoicePresenceEvictionReason};
use cheenhub_contracts::rest::AuthUser;
use dioxus::prelude::*;

use crate::features::audio_playback::AudioPlaybackHandle;
use crate::features::camera::CameraHandle;
use crate::features::microphone::MicrophoneHandle;
use crate::features::realtime::RealtimeHandle;
use crate::features::screen_share::ScreenShareHandle;

use crate::features::voice_chat::room_presence::VoiceRoomParticipants;
use crate::features::voice_chat::speaking::SpeakingUserActivity;

use super::eviction::VoiceDisconnectionCandidate;
use super::{VoiceConnectionState, VoiceJoinConfirmation, VoiceMediaSession, VoiceRoomTarget};

/// Состояние и зависимости для создания контекста голосового подключения.
pub(in crate::features::voice_chat) struct VoiceConnectionParts {
    /// Основное состояние голосового подключения.
    pub(in crate::features::voice_chat) state: Signal<VoiceConnectionState>,
    /// Название комнаты, из которой исключили пользователя.
    pub(in crate::features::voice_chat) kicked_from_room: Signal<Option<String>>,
    /// Конфликт входа, требующий подтверждения отключения устройства.
    pub(in crate::features::voice_chat) join_confirmation: Signal<Option<VoiceJoinConfirmation>>,
    /// Уведомление о вытеснении именно этого голосового подключения.
    pub(in crate::features::voice_chat) eviction_notice:
        Signal<Option<VoicePresenceEvictionReason>>,
    /// Вытеснение, пришедшее до ответа сервера с UUID голосовой сессии.
    pub(in crate::features::voice_chat) pending_eviction: Rc<RefCell<Option<VoicePresenceEvicted>>>,
    /// Завершённая сессия, для которой ещё может прийти точная причина вытеснения.
    pub(in crate::features::voice_chat) disconnected_presence:
        Rc<RefCell<Option<VoiceDisconnectionCandidate>>>,
    /// Сигналы активности речи участников.
    pub(in crate::features::voice_chat) speaking_users: Signal<Vec<SpeakingUserActivity>>,
    /// Кэш снимков участников комнат.
    pub(in crate::features::voice_chat) room_snapshots: Signal<Vec<VoiceRoomParticipants>>,
    /// Комната, в которой пользователь был до последнего обрыва realtime.
    pub(in crate::features::voice_chat) remembered_room: Signal<Option<VoiceRoomTarget>>,
    /// Подтверждённое основное голосовое подключение.
    pub(in crate::features::voice_chat) media_session: Signal<Option<VoiceMediaSession>>,
    /// Поколения таймеров активности речи.
    pub(in crate::features::voice_chat) speaking_generations: Rc<RefCell<HashMap<String, u64>>>,
    /// Счётчик поколений join-операций для отброса устаревших ответов.
    pub(in crate::features::voice_chat) join_generation: Rc<Cell<u64>>,
    /// Последний битрейт из realtime-события текущего подключения.
    pub(in crate::features::voice_chat) realtime_bitrate: Rc<RefCell<Option<(String, u32)>>>,
    /// Ревизия качества, общая для всех handle провайдера.
    pub(in crate::features::voice_chat) quality_revision: Rc<Cell<Option<u64>>>,
    /// Последние видеолимиты текущего подключения.
    pub(in crate::features::voice_chat) realtime_video_limits:
        Rc<RefCell<Option<(String, cheenhub_contracts::ServerLimits)>>>,
    /// Realtime-контекст клиента.
    pub(in crate::features::voice_chat) realtime: RealtimeHandle,
    /// Контекст захвата микрофона.
    pub(in crate::features::voice_chat) microphone: MicrophoneHandle,
    /// Контекст захвата камеры.
    pub(in crate::features::voice_chat) camera: CameraHandle,
    /// Контекст демонстрации экрана.
    pub(in crate::features::voice_chat) screen_share: ScreenShareHandle,
    /// Контекст входящего воспроизведения голосовой сессии.
    pub(in crate::features::voice_chat) playback: AudioPlaybackHandle,
    /// Текущий пользователь.
    pub(in crate::features::voice_chat) current_user: AuthUser,
}
