//! Модули клиентских функций.

pub(crate) mod app;
pub(crate) mod application_focus;
pub(crate) mod application_update;
pub(crate) mod audio_playback;
pub(crate) mod auth;
pub(crate) mod autostart;
pub(crate) mod camera;
pub(crate) mod clipboard;
/// Локальные инструменты разработчика и их сохраненные настройки.
pub(crate) mod developer_mode;
/// Просмотр и экспорт локальных диагностических событий.
pub(crate) mod diagnostics;
/// Проверка и подтверждение внешних переходов.
pub(crate) mod external_link;
pub(crate) mod host_settings;
pub(crate) mod image_picker;
pub(crate) mod landing;
pub(crate) mod legal;
/// Базовые значения лимитов качества для DM-fallback.
pub(crate) mod limits;
/// Отображение Markdown сообщений через компоненты Dioxus.
pub(crate) mod markdown_view;
/// Единая форма ввода и отправки сообщений.
pub(crate) mod message_composer;
pub(crate) mod microphone;
pub(crate) mod network;
pub(crate) mod notifications;
pub(crate) mod privacy;
pub(crate) mod pwa;
pub(crate) mod realtime;
pub(crate) mod runtime;
pub(crate) mod screen_share;
/// Персональная организация списка серверов.
pub(crate) mod server_layout;
/// Метаданные серверов, роли и права текущего пользователя.
pub(crate) mod server_registry;
pub(crate) mod server_settings;
pub(crate) mod single_instance;
pub(crate) mod social;
pub(crate) mod system_tray;
pub(crate) mod text_chat;
pub(crate) mod toast;
/// Индикатор набора сообщения в комнатах и личных диалогах.
pub(crate) mod typing;
pub(crate) mod user_settings;
pub(crate) mod video_encoding;
pub(crate) mod voice_chat;
