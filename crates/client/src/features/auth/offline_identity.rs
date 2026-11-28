//! Идентичность сохранённой сессии исключительно для локального просмотра кеша.

use cheenhub_contracts::rest::AuthVerificationKey;
use dioxus_sdk_storage::{LocalStorage, StorageBacking};
use sha2::{Digest, Sha256};
use uuid::Uuid;

fn key() -> String {
    let backend = crate::config::api_url("/auth/verification-key").expect("valid backend URL");
    format!(
        "cheenhub.offline-verification-key.v1.{}",
        hex::encode(Sha256::digest(backend.as_str().as_bytes()))
    )
}

/// Сохраняет публичный ключ, уже полученный и проверенный штатным auth-клиентом.
pub(super) fn save_key(verification_key: &AuthVerificationKey) {
    if let Err(error) = LocalStorage::try_set(key(), verification_key) {
        dioxus::prelude::warn!(%error, "could not persist offline verification key");
    }
}

/// Возвращает владельца локального кеша по подписи сохранённого JWT.
///
/// Истечение срока JWT допустимо только для просмотра ранее сохранённых данных.
/// Результат не подтверждает активную сессию и не разрешает сетевые операции.
pub(crate) fn cached_user_id() -> Option<Uuid> {
    let tokens = super::storage::load()?;
    let key = LocalStorage::get::<AuthVerificationKey>(&key()).or_else(|| {
        let backend = crate::config::api_url("/auth/verification-key").ok()?;
        LocalStorage::get(&format!("cheenhub.offline-verification-key.v1:{backend}"))
    })?;
    let claims = super::jwt::verify_signature(&tokens.access_token, &key).ok()?;
    Uuid::parse_str(&claims.sub).ok()
}
