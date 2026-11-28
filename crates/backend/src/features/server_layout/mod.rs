//! Персональная организация списка серверов, отдельно от членства и метаданных.

mod admission;
mod application;
/// Ограничивает число незавершённых действий раскладки и членства.
pub(crate) use admission::LayoutAdmission;
/// Удерживает резервацию ресурсов до завершения принятой операции.
pub(crate) use admission::LayoutAdmissionPermit;
mod domain;
/// Хранилище конфигураций и подтверждённых действий.
pub(crate) mod infrastructure;
/// Realtime-адаптер персональной конфигурации.
pub(crate) mod realtime;
mod receipt_cleanup;
mod transport;

pub(crate) use application::{reconcile_deleted_membership, reconcile_membership};
/// Запускает периодическую очистку подтверждений операций PostgreSQL.
pub(crate) use receipt_cleanup::run_receipt_cleanup;
pub(crate) use transport::routes;
