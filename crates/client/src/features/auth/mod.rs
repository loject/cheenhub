//! UI-функция аутентификации для веб-клиента CheenHub.

pub(crate) mod account_deletion_api;
pub(crate) mod api;
pub(crate) mod browser_handoff;
#[cfg(all(feature = "desktop", any(target_os = "linux", target_os = "windows")))]
pub(crate) mod browser_login;
mod components;
pub(crate) mod desktop_oauth;
mod domain;
pub(crate) mod google_sign_in;
pub(crate) mod guest_guard;
mod http;
pub(crate) mod jwt;
mod messages;
/// Локальная идентичность для просмотра ранее сохранённых данных без сети.
pub(crate) mod offline_identity;
mod pages;
mod profile_api;
mod refresh;
mod refresh_lock;
pub(crate) mod sessions_api;
mod storage;

pub(crate) use components::desktop_google_button::DesktopGoogleButton;
pub(crate) use components::legal_acceptance_fields::{
    LegalAcceptanceAction, LegalAcceptanceFields,
};
pub(crate) use components::oauth_registration_form::OAuthRegistrationForm;
pub(crate) use components::token_refresher::TokenRefresher;
pub(crate) use pages::forgot_password_page::ForgotPasswordPage;
pub(crate) use pages::login_page::LoginPage;
pub(crate) use pages::register_page::RegisterPage;
pub(crate) use pages::reset_password_page::ResetPasswordPage;
pub(crate) use refresh::SessionEnd;

pub(crate) use pages::restore_account_page::RestoreAccountPage;
