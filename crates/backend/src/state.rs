//! Общее состояние приложения бэкенда.

use std::sync::Arc;

use tokio::sync::Semaphore;

use crate::features::auth::email::AuthMailer;
use crate::features::auth::infrastructure::AuthStore;
use crate::features::auth::security::keys::AuthKeys;
use crate::features::host_settings::infrastructure::HostSettingsStore;
use crate::features::host_settings::metrics_monitor::HostMetricsMonitor;
use crate::features::images::infrastructure::ImageStore;
use crate::features::push_notifications::application::PushNotifications;
use crate::features::server_subscriptions::application::ServerQualityChanges;
use crate::features::server_subscriptions::infrastructure::ServerSubscriptionStore;
use crate::features::servers::infrastructure::ServerStore;
use crate::features::social::infrastructure::SocialStore;
use crate::features::text_chat::infrastructure::{ChatAttachmentObjectStore, TextChatStore};
use crate::features::typing::infrastructure::InMemoryTypingStore;
use crate::features::voice_chat::infrastructure::{
    InMemoryDirectCallStore, InMemoryVoicePresenceStore, InMemoryVoiceRoomInviteStore,
};
use crate::realtime::hub::RealtimeHub;
use crate::telemetry::HostLogHub;

const CONTACT_PAIR_LOCK_SHARDS: usize = 256;

/// Синхронизирует операции контакта и блокировки одной пары пользователей внутри процесса.
///
/// Фиксированное число сегментов не допускает накопления mutex для произвольных пар.
/// Разные пары могут изредка попадать в один сегмент и ожидать друг друга.
pub(crate) struct ContactPairGuards {
    slots: [tokio::sync::Mutex<()>; CONTACT_PAIR_LOCK_SHARDS],
}

impl Default for ContactPairGuards {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| tokio::sync::Mutex::new(())),
        }
    }
}

impl ContactPairGuards {
    /// Захватывает общий для обоих направлений пары mutex до завершения контактной операции.
    pub(crate) async fn lock(
        &self,
        left: &uuid::Uuid,
        right: &uuid::Uuid,
    ) -> tokio::sync::MutexGuard<'_, ()> {
        use std::hash::{Hash, Hasher};

        let (first, second) = if left <= right {
            (left, right)
        } else {
            (right, left)
        };
        let mut hasher = std::hash::DefaultHasher::new();
        first.hash(&mut hasher);
        second.hash(&mut hasher);
        let index = (hasher.finish() as usize) % CONTACT_PAIR_LOCK_SHARDS;
        self.slots[index].lock().await
    }
}

/// Общее состояние приложения бэкенда.
#[derive(Clone)]
pub(crate) struct AppState {
    /// Синхронизация контактных операций с применением блокировок.
    pub(crate) contact_pair_guards: Arc<ContactPairGuards>,
    /// Бэкенд хранения аутентификации.
    pub(crate) auth_store: Arc<dyn AuthStore>,
    /// Отправитель писем аутентификации.
    pub(crate) auth_mailer: Arc<dyn AuthMailer>,
    /// Хранилище глобальных владельцев и настроек хоста.
    pub(crate) host_settings_store: Arc<dyn HostSettingsStore>,
    /// Оперативная история системной нагрузки хоста.
    pub(crate) host_metrics: Arc<HostMetricsMonitor>,
    /// Оперативный журнал событий текущего процесса.
    pub(crate) host_logs: Arc<HostLogHub>,
    /// Бэкенд хранения серверов.
    pub(crate) server_store: Arc<dyn ServerStore>,
    /// Персональные конфигурации порядка серверов.
    pub(crate) layout_store: Arc<crate::features::server_layout::infrastructure::LayoutStore>,
    /// Общий допуск операций раскладки и изменений членства.
    pub(crate) layout_admission: Arc<crate::features::server_layout::LayoutAdmission>,
    /// Бэкенд хранения подписок сервера.
    pub(crate) subscription_store: Arc<dyn ServerSubscriptionStore>,
    /// Очередь сохранения и публикации изменений качества по серверу.
    pub(crate) server_quality_changes: Arc<ServerQualityChanges>,
    /// Бэкенд хранения друзей и личных сообщений.
    pub(crate) social_store: Arc<dyn SocialStore>,
    /// Бэкенд хранения текстового чата.
    pub(crate) text_chat_store: Arc<dyn TextChatStore>,
    /// Бэкенд объектного хранения вложений текстового чата.
    pub(crate) chat_attachment_object_store: Arc<dyn ChatAttachmentObjectStore>,
    /// Бэкенд хранения изображений.
    pub(crate) image_store: Arc<dyn ImageStore>,
    /// Координатор регистрации и постоянной доставки push-уведомлений.
    pub(crate) push_notifications: Arc<PushNotifications>,
    /// Очередь на уровне процесса, ограничивающая параллельность обработки изображений.
    pub(crate) image_processing_queue: Arc<Semaphore>,
    /// Активное присутствие в голосовых комнатах.
    pub(crate) voice_presence_store: Arc<InMemoryVoicePresenceStore>,
    /// Приглашения в серверные голосовые комнаты.
    pub(crate) voice_room_invite_store: Arc<InMemoryVoiceRoomInviteStore>,
    /// Незавершённые приглашения и активные личные звонки.
    pub(crate) direct_call_store: Arc<InMemoryDirectCallStore>,
    /// Оперативное состояние набора сообщения в комнатах и личных диалогах.
    pub(crate) typing_store: Arc<InMemoryTypingStore>,
    /// Общий реестр потоков realtime и хаб вещания.
    pub(crate) realtime_hub: Arc<RealtimeHub>,
    /// Ключи подписи Access JWT.
    pub(crate) auth_keys: AuthKeys,
    /// Время жизни Access JWT в минутах.
    pub(crate) access_token_lifetime_minutes: i64,
    /// Время жизни Refresh токена в днях.
    pub(crate) refresh_token_lifetime_days: i64,
    /// ID клиента Google OAuth.
    pub(crate) google_oauth_client_id: Option<String>,
    /// Секрет клиента Google OAuth.
    pub(crate) google_oauth_client_secret: Option<String>,
    /// URI перенаправления Google OAuth, зарегистрированный для этого бэкенда.
    pub(crate) google_oauth_redirect_uri: Option<String>,
    /// Базовый URL клиента браузера после обратных вызовов OAuth.
    pub(crate) cheenhub_client_base_url: String,
    /// Публичный базовый URL REST API для сгенерированных ссылок на ресурсы.
    pub(crate) cheenhub_api_base_url: String,
    /// Время жизни состояния OAuth в минутах.
    pub(crate) oauth_state_lifetime_minutes: i64,
    /// Время жизни передачи OAuth в минутах.
    pub(crate) oauth_handoff_lifetime_minutes: i64,
    /// Время жизни намерения регистрации OAuth в минутах.
    pub(crate) oauth_registration_lifetime_minutes: i64,
    /// Время жизни токена сброса пароля в минутах.
    pub(crate) password_reset_token_lifetime_minutes: i64,
}
