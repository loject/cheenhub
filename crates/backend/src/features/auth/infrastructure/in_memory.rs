use super::in_memory_desktop_oauth as desktop;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

pub(super) mod model;
mod oauth;

use super::in_memory_refresh as refresh;
use crate::features::auth::domain::*;
use crate::features::auth::infrastructure::*;
use model::*;

#[derive(Default)]
pub(crate) struct InMemoryAuthStore {
    pub(super) state: Mutex<InMemoryState>,
    lifecycle: std::sync::Arc<tokio::sync::Mutex<()>>,
}

#[async_trait]
impl AuthStore for InMemoryAuthStore {
    async fn lock_account_lifecycle(
        &self,
        _user_id: &Uuid,
    ) -> anyhow::Result<AccountLifecycleGuard> {
        Ok(AccountLifecycleGuard::InMemory {
            _guard: self.lifecycle.clone().lock_owned().await,
        })
    }

    async fn account_deletion(&self, user_id: &Uuid) -> anyhow::Result<Option<AccountDeletion>> {
        super::in_memory_deletion::account_deletion(&self.state, user_id)
    }

    async fn begin_account_deletion(
        &self,
        user_id: &Uuid,
        token_hash: String,
        now: DateTime<Utc>,
        restore_until: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        super::in_memory_deletion::begin_account_deletion(
            &self.state,
            user_id,
            token_hash,
            now,
            restore_until,
        )
    }

    async fn restore_account(&self, token_hash: &str, now: DateTime<Utc>) -> anyhow::Result<bool> {
        super::in_memory_deletion::restore_account(&self.state, token_hash, now)
    }

    async fn expired_account_deletion_ids(&self, now: DateTime<Utc>) -> anyhow::Result<Vec<Uuid>> {
        super::in_memory_deletion::expired_account_deletion_ids(&self.state, now)
    }

    async fn claim_account_finalization(
        &self,
        user_id: &Uuid,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        super::in_memory_deletion::claim_account_finalization(&self.state, user_id, now)
    }

    async fn finalize_account_deletion(
        &self,
        user_id: &Uuid,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        super::in_memory_deletion::finalize_account_deletion(&self.state, user_id, now)
    }

    async fn insert_desktop_oauth_attempt(
        &self,
        attempt: DesktopOAuthAttempt,
    ) -> anyhow::Result<()> {
        desktop::insert(&self.state, attempt)
    }

    async fn desktop_oauth_attempt_by_state_hash(
        &self,
        state_hash: &str,
    ) -> anyhow::Result<Option<Uuid>> {
        desktop::find_by_state(&self.state, state_hash)
    }

    async fn desktop_oauth_status(
        &self,
        id: &Uuid,
        secret_hash: &str,
        now: DateTime<Utc>,
    ) -> anyhow::Result<Option<DesktopOAuthStatus>> {
        desktop::status(&self.state, id, secret_hash, now)
    }

    async fn desktop_oauth_attempt_is_pending(
        &self,
        id: &Uuid,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        desktop::is_pending(&self.state, id, now)
    }

    async fn finish_desktop_oauth_attempt(
        &self,
        id: &Uuid,
        kind: String,
        user_id: Option<Uuid>,
        identity: DesktopOAuthIdentity,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        desktop::finish(&self.state, id, kind, user_id, identity, now)
    }

    async fn desktop_oauth_identity_for_handoff(
        &self,
        handoff_id: &Uuid,
    ) -> anyhow::Result<Option<DesktopOAuthIdentity>> {
        desktop::identity_for_handoff(&self.state, handoff_id)
    }

    async fn fail_desktop_oauth_attempt(
        &self,
        id: &Uuid,
        message: String,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        desktop::fail(&self.state, id, message, now)
    }

    async fn cancel_desktop_oauth_attempt(
        &self,
        id: &Uuid,
        secret_hash: &str,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        desktop::cancel(&self.state, id, secret_hash, now)
    }

    async fn insert_user(
        &self,
        nickname: String,
        email: String,
        email_normalized: String,
        password_hash: Option<String>,
        legal_acceptance: RegistrationLegalAcceptance,
        now: DateTime<Utc>,
    ) -> Result<UserAccount, InsertUserError> {
        super::in_memory_user::insert_user(
            &self.state,
            nickname,
            email,
            email_normalized,
            password_hash,
            legal_acceptance,
            now,
        )
    }

    async fn count_registered_users(&self) -> anyhow::Result<u64> {
        super::in_memory_user::count_registered_users(&self.state)
    }

    async fn list_registered_users(
        &self,
        offset: u64,
        limit: u64,
    ) -> anyhow::Result<Vec<UserAccount>> {
        super::in_memory_user::list_registered_users(&self.state, offset, limit)
    }

    async fn find_user_by_email(
        &self,
        email_normalized: &str,
    ) -> anyhow::Result<Option<UserAccount>> {
        super::in_memory_user::find_user_by_email(&self.state, email_normalized)
    }

    async fn find_user_by_id(&self, user_id: &Uuid) -> anyhow::Result<Option<UserAccount>> {
        super::in_memory_user::find_user_by_id(&self.state, user_id)
    }

    async fn find_users_by_ids(&self, user_ids: &[Uuid]) -> anyhow::Result<Vec<UserAccount>> {
        super::in_memory_user::find_users_by_ids(&self.state, user_ids)
    }

    async fn search_users_by_nickname(
        &self,
        query: &str,
        limit: u64,
    ) -> anyhow::Result<Vec<UserAccount>> {
        super::in_memory_user::search_users_by_nickname(&self.state, query, limit)
    }

    async fn update_user_nickname(
        &self,
        user_id: &Uuid,
        session_id: &Uuid,
        nickname: String,
        now: DateTime<Utc>,
        cooldown: Duration,
    ) -> Result<Option<UserAccount>, UpdateUserNicknameError> {
        super::in_memory_profile::update_user_nickname(
            &self.state,
            user_id,
            session_id,
            nickname,
            now,
            cooldown,
        )
    }

    async fn update_user_avatar_image_id(
        &self,
        user_id: &Uuid,
        image_id: Uuid,
        _now: DateTime<Utc>,
    ) -> anyhow::Result<Option<UserAccount>> {
        super::in_memory_profile::update_user_avatar_image_id(&self.state, user_id, image_id)
    }

    async fn avatar_image_ids_by_user_ids(
        &self,
        user_ids: &[Uuid],
    ) -> anyhow::Result<HashMap<Uuid, Uuid>> {
        super::in_memory_user::avatar_image_ids_by_user_ids(&self.state, user_ids)
    }

    async fn change_user_password(
        &self,
        user_id: &Uuid,
        session_id: &Uuid,
        password_hash: String,
        now: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        super::in_memory_profile::change_user_password(
            &self.state,
            user_id,
            session_id,
            password_hash,
            now,
        )
    }

    async fn create_session(
        &self,
        user_id: &Uuid,
        refresh_hash: String,
        user_agent: Option<&str>,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> anyhow::Result<Uuid> {
        refresh::create_session(
            &self.state,
            user_id,
            refresh_hash,
            user_agent,
            now,
            expires_at,
        )
    }

    async fn find_active_refresh(
        &self,
        token_hash: &str,
        now: DateTime<Utc>,
    ) -> anyhow::Result<Option<RefreshSession>> {
        refresh::find_active_refresh(&self.state, token_hash, now)
    }

    async fn rotate_refresh(
        &self,
        old_refresh_id: &Uuid,
        session_id: &Uuid,
        next_hash: String,
        user_agent: Option<&str>,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> anyhow::Result<super::RotateRefreshOutcome> {
        refresh::rotate_refresh(
            &self.state,
            old_refresh_id,
            session_id,
            next_hash,
            user_agent,
            now,
            expires_at,
        )
    }

    async fn revoke_refresh_session(
        &self,
        token_hash: &str,
        now: DateTime<Utc>,
    ) -> anyhow::Result<Option<Uuid>> {
        refresh::revoke_refresh_session(&self.state, token_hash, now)
    }

    async fn revoke_session_on_refresh_reuse(
        &self,
        token_hash: &str,
        now: DateTime<Utc>,
        concurrent_rotation_after: DateTime<Utc>,
    ) -> anyhow::Result<super::RefreshReuseOutcome> {
        refresh::revoke_session_on_refresh_reuse(
            &self.state,
            token_hash,
            now,
            concurrent_rotation_after,
        )
    }

    async fn session_is_active(
        &self,
        session_id: &Uuid,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        refresh::session_is_active(&self.state, session_id, now)
    }

    async fn list_active_sessions(
        &self,
        user_id: &Uuid,
        now: DateTime<Utc>,
    ) -> anyhow::Result<Vec<UserSession>> {
        refresh::list_active_sessions(&self.state, user_id, now)
    }

    async fn record_session_user_agent(
        &self,
        session_id: &Uuid,
        user_agent: &str,
        now: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;
        refresh::record_session_user_agent(&mut state, *session_id, user_agent, now);
        Ok(())
    }

    async fn revoke_user_session(
        &self,
        user_id: &Uuid,
        session_id: &Uuid,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        refresh::revoke_user_session(&self.state, user_id, session_id, now)
    }

    async fn revoke_user_sessions(&self, user_id: &Uuid, now: DateTime<Utc>) -> anyhow::Result<()> {
        super::in_memory_password_reset::revoke_user_sessions(&self.state, user_id, now)
    }

    async fn insert_password_reset_token(
        &self,
        user_id: &Uuid,
        token_hash: String,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        super::in_memory_password_reset::insert_password_reset_token(
            &self.state,
            user_id,
            token_hash,
            now,
            expires_at,
        )
    }

    async fn find_active_password_reset_token(
        &self,
        token_hash: &str,
        now: DateTime<Utc>,
    ) -> anyhow::Result<Option<PasswordResetToken>> {
        super::in_memory_password_reset::find_active_password_reset_token(
            &self.state,
            token_hash,
            now,
        )
    }

    async fn complete_password_reset(
        &self,
        token_hash: &str,
        password_hash: String,
        now: DateTime<Utc>,
    ) -> anyhow::Result<Option<PasswordResetToken>> {
        super::in_memory_password_reset::complete_password_reset(
            &self.state,
            token_hash,
            password_hash,
            now,
        )
    }
}

pub(super) fn poisoned() -> anyhow::Error {
    anyhow::anyhow!("in-memory auth store lock poisoned")
}
