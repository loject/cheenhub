//! Персональная организация списка серверов, независимо от реестра метаданных.

mod api;
mod auto_scroll;
mod cache;
mod catalog_cache;
mod create_folder_modal;
mod drop_zones;
mod focus;
mod folder_dialog;
mod folder_members;
mod folder_preview_avatar;
mod folder_view;
mod interaction;
mod offline_catalog;
mod offline_folder_members;
mod offline_list;
mod presence;
mod projection;
mod rail_server;

/// Отметка актуальности сетевого каталога относительно персональной раскладки.
pub(crate) use catalog_cache::CatalogObservation;
/// Фиксация начала подтверждаемой загрузки каталога.
pub(crate) use catalog_cache::begin_catalog_load;
/// Сохранение подтверждённого каталога в офлайн-кеше.
pub(crate) use catalog_cache::save_catalog;
pub(crate) use offline_list::OfflineServerList;
mod motion;
mod ordering;
mod realtime;
mod server_list;
mod sort_menu;
mod state;
mod touch;
mod touch_runtime;
mod touch_targets;

pub(crate) use server_list::ServerLayoutList;
