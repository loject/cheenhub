//! Клиент API аутентификации.

use cheenhub_contracts::rest::{
    ApiError, AuthResponse, AuthUser, AuthVerificationKey, LoginRequest, LogoutRequest, OAuthFlow,
    OAuthRegistrationRequest, OAuthStartRequest, PasswordResetConfirmRequest, PasswordResetRequest,
    RegisterRequest,
};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::features::auth::{jwt, messages, storage};

const NETWORK_ERROR_MESSAGE: &str = messages::NETWORK_ERROR_MESSAGE;

pub(crate) use super::http::{delete, get, patch, post, put};
pub(crate) use super::profile_api::{
    change_current_user_password, update_current_user, update_current_user_avatar,
};
pub(crate) use super::refresh::refresh_access_token;

/// Регистрирует новую учетную запись и сохраняет возвращенные токены.
pub(crate) async fn register(request: RegisterRequest) -> Result<AuthUser, String> {
    let key = jwt::load_verification_key()
        .await
        .map_err(|error| error.to_string())?;
    let response = post_json("/auth/register", &request).await?;
    save_response(response, &key)
}

/// Входит по email и паролю и сохраняет возвращенные токены.
pub(crate) async fn login(request: LoginRequest) -> Result<AuthUser, String> {
    let key = jwt::load_verification_key()
        .await
        .map_err(|error| error.to_string())?;
    let response = post_json("/auth/login", &request).await?;
    save_response(response, &key)
}

/// Проверяет подпись JWT перед сохранением сессии, полученной через системный браузер.
#[cfg(all(feature = "desktop", any(target_os = "linux", target_os = "windows")))]
pub(crate) async fn save_browser_auth_response(response: AuthResponse) -> Result<AuthUser, String> {
    let key = jwt::load_verification_key()
        .await
        .map_err(|error| error.to_string())?;
    save_response(response, &key)
}

/// Запрашивает письмо для сброса пароля для учетной записи.
pub(crate) async fn request_password_reset(request: PasswordResetRequest) -> Result<(), String> {
    post_empty("/auth/password-reset/request", &request).await
}

/// Подтверждает токен сброса пароля и сохраняет новый пароль.
pub(crate) async fn confirm_password_reset(
    request: PasswordResetConfirmRequest,
) -> Result<(), String> {
    post_empty("/auth/password-reset/confirm", &request).await
}

/// Запускает вход через Google OAuth и возвращает URL авторизации провайдера.
pub(crate) async fn start_google_oauth() -> Result<String, String> {
    start_oauth("/auth/oauth/google/start", OAuthFlow::Login, None).await
}

/// Запускает привязку аккаунта Google и возвращает URL авторизации провайдера.
pub(crate) async fn start_google_account_link() -> Result<String, String> {
    let access_token = fresh_access_token().await?;
    start_oauth(
        "/auth/oauth/google/start",
        OAuthFlow::Link,
        Some(access_token),
    )
    .await
}

/// Завершает вход через OAuth с кодом handoff от бэкенда.
pub(crate) async fn complete_google_oauth(handoff_code: String) -> Result<OAuthCompletion, String> {
    complete_oauth("/auth/oauth/google/complete", handoff_code).await
}

/// Завершает регистрацию через Google после отдельных юридических подтверждений.
pub(crate) async fn register_with_google_oauth(
    request: OAuthRegistrationRequest,
) -> Result<OAuthCompletion, String> {
    let key = jwt::load_verification_key()
        .await
        .map_err(|error| error.to_string())?;
    let response = post_json("/auth/oauth/google/register", &request).await?;
    save_response(response, &key).map(OAuthCompletion::Authenticated)
}

/// Завершает привязку аккаунта через OAuth с кодом handoff от бэкенда.
pub(crate) async fn complete_google_account_link(handoff_code: String) -> Result<(), String> {
    match complete_oauth("/auth/oauth/google/complete", handoff_code).await? {
        OAuthCompletion::Authenticated(_) | OAuthCompletion::Linked => Ok(()),
        OAuthCompletion::RegistrationRequired(_) => {
            Err("Этот Google аккаунт нужно сначала зарегистрировать.".to_owned())
        }
    }
}

/// Загружает привязанные внешние аккаунты текущего пользователя.
pub(crate) async fn linked_accounts() -> Result<Vec<LinkedAccount>, String> {
    let access_token = fresh_access_token().await?;
    let response = get("/auth/linked-accounts")
        .header("Authorization", &format!("Bearer {access_token}"))
        .send()
        .await
        .map_err(|_| "Не удалось связаться с сервером.".to_owned())?;

    if response.status().is_success() {
        return parse_linked_accounts(response).await;
    }

    Err(read_error(response).await)
}

/// Отвязывает внешний аккаунт от текущего пользователя.
pub(crate) async fn unlink_account(provider: &str) -> Result<(), String> {
    if provider != "google" {
        return Err("Этот провайдер пока нельзя отключить.".to_owned());
    }
    let access_token = fresh_access_token().await?;
    let response = post("/auth/linked-accounts/google/unlink")
        .header("Authorization", &format!("Bearer {access_token}"))
        .send()
        .await
        .map_err(|_| "Не удалось связаться с сервером.".to_owned())?;

    if response.status().is_success() {
        Ok(())
    } else {
        Err(read_error(response).await)
    }
}

/// Возвращает, доступна ли локально пара токенов.
pub(crate) fn has_tokens() -> bool {
    storage::load().is_some()
}

/// Загружает текущего аутентифицированного пользователя, обновляя access token при необходимости.
///
/// Каждый запрос профиля имеет дедлайн. Обновление сессии выполняется
/// по штатным правилам ротации токенов.
pub(crate) async fn current_user() -> Result<AuthUser, String> {
    const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
    let access_token = fresh_access_token().await?;
    let response = get("/auth/me")
        .header("Authorization", &format!("Bearer {access_token}"))
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|_| NETWORK_ERROR_MESSAGE.to_owned())?;

    if response.status() == StatusCode::UNAUTHORIZED {
        let access_token = refresh_access_token().await?;
        return get("/auth/me")
            .header("Authorization", &format!("Bearer {access_token}"))
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| NETWORK_ERROR_MESSAGE.to_owned())?
            .json::<AuthUser>()
            .await
            .map_err(|_| "Не удалось прочитать ответ сервера.".to_owned());
    }

    if response.status().is_success() {
        return response
            .json::<AuthUser>()
            .await
            .map_err(|_| "Не удалось прочитать ответ сервера.".to_owned());
    }

    Err(read_error(response).await)
}

/// Делает текущую refresh-сессию недействительной и очищает сохраненные токены после попытки.
pub(crate) async fn logout() -> Result<(), String> {
    let Some(tokens) = storage::load() else {
        storage::clear();
        return Ok(());
    };

    let response = post("/auth/logout")
        .json(&LogoutRequest {
            refresh_token: tokens.refresh_token,
        })
        .send()
        .await;
    storage::clear();
    let response = response.map_err(|_| NETWORK_ERROR_MESSAGE.to_owned())?;

    if response.status().is_success() {
        Ok(())
    } else {
        Err(read_error(response).await)
    }
}

pub(crate) async fn fresh_access_token() -> Result<String, String> {
    let Some(tokens) = storage::load() else {
        return Err("Войди, чтобы продолжить.".to_owned());
    };

    let key = jwt::load_verification_key()
        .await
        .map_err(|error| error.to_string())?;
    if jwt::is_fresh(&tokens.access_token, &key) {
        return Ok(tokens.access_token);
    }

    refresh_access_token().await
}

/// Возвращает действительный токен именно для владельца вызывающей оболочки.
///
/// При смене аккаунта в другом окне не разрешает выполнить запрос от имени
/// нового пользователя из старого компонента, даже после обновления JWT.
pub(crate) async fn fresh_access_token_for_user(user_id: &str) -> Result<String, String> {
    let token = fresh_access_token().await?;
    let key = jwt::load_verification_key()
        .await
        .map_err(|error| error.to_string())?;
    jwt::verify_for_user(&token, &key, user_id).map_err(|error| {
        tracing::warn!(%error, "rejected access token for a different application identity");
        "Сессия изменилась. Открой приложение заново.".to_owned()
    })?;
    Ok(token)
}

/// Результат завершения OAuth, возвращаемый auth API.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum OAuthCompletion {
    /// OAuth completed with a full auth session.
    Authenticated(AuthUser),
    /// OAuth completed, but the user must choose a CheenHub nickname.
    RegistrationRequired(OAuthRegistrationRequired),
    /// OAuth account linking completed.
    Linked,
}

/// Дополнительные данные, необходимые для завершения регистрации OAuth.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OAuthRegistrationRequired {
    /// Одноразовый токен завершения регистрации.
    pub(crate) registration_token: String,
    /// Email address returned by the OAuth provider when available.
    pub(crate) email: Option<String>,
    /// Suggested display name returned by the OAuth provider when available.
    pub(crate) suggested_nickname: Option<String>,
}

/// Привязанный внешний аккаунт, показываемый в настройках пользователя.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinkedAccount {
    /// OAuth provider identifier such as `google`.
    pub(crate) provider: String,
    /// Human-readable provider label.
    #[serde(default)]
    pub(crate) provider_label: Option<String>,
    /// Email address exposed by the provider.
    #[serde(default)]
    pub(crate) email: Option<String>,
    /// Provider account display name.
    #[serde(default)]
    pub(crate) display_name: Option<String>,
    /// Provider-side account identifier, if exposed by the API.
    #[serde(default)]
    pub(crate) provider_user_id: Option<String>,
    /// RFC 3339 link timestamp, if exposed by the API.
    #[serde(default)]
    pub(crate) linked_at: Option<String>,
}

#[derive(Serialize)]
struct OAuthCompleteRequest {
    handoff_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    nickname: Option<String>,
}

async fn start_oauth(
    path: &str,
    flow: OAuthFlow,
    access_token: Option<String>,
) -> Result<String, String> {
    let mut request = post(path);
    if let Some(access_token) = access_token {
        request = request.header("Authorization", &format!("Bearer {access_token}"));
    }

    let response = request
        .json(&OAuthStartRequest { flow })
        .send()
        .await
        .map_err(|_| "Не удалось связаться с сервером.".to_owned())?;

    if !response.status().is_success() {
        return Err(read_error(response).await);
    }

    let value = response
        .json::<Value>()
        .await
        .map_err(|_| "Не удалось прочитать ответ сервера.".to_owned())?;

    value
        .get("authorization_url")
        .or_else(|| value.get("redirect_url"))
        .or_else(|| value.get("url"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| "Сервер не вернул ссылку для входа через Google.".to_owned())
}

async fn complete_oauth(path: &str, handoff_code: String) -> Result<OAuthCompletion, String> {
    let key = jwt::load_verification_key()
        .await
        .map_err(|error| error.to_string())?;
    let response = post(path)
        .json(&OAuthCompleteRequest {
            handoff_code,
            nickname: None,
        })
        .send()
        .await
        .map_err(|_| "Не удалось связаться с сервером.".to_owned())?;

    if !response.status().is_success() {
        return Err(read_error(response).await);
    }

    let value = response
        .json::<Value>()
        .await
        .map_err(|_| "Не удалось прочитать ответ сервера.".to_owned())?;

    parse_oauth_completion(value, &key)
}

pub(super) fn parse_oauth_completion(
    value: Value,
    key: &AuthVerificationKey,
) -> Result<OAuthCompletion, String> {
    if let Ok(response) = serde_json::from_value::<AuthResponse>(value.clone()) {
        return save_response(response, key).map(OAuthCompletion::Authenticated);
    }

    let kind = value
        .get("kind")
        .or_else(|| value.get("status"))
        .or_else(|| value.get("type"))
        .and_then(Value::as_str)
        .unwrap_or_default();

    if kind == "registration_required" || kind == "RegistrationRequired" {
        return Ok(OAuthCompletion::RegistrationRequired(
            registration_required_from_value(&value),
        ));
    }

    if let Some(response_value) = value
        .get("auth_response")
        .or_else(|| value.get("auth"))
        .or_else(|| value.get("authenticated"))
    {
        let response = serde_json::from_value::<AuthResponse>(response_value.clone())
            .map_err(|_| "Не удалось прочитать ответ сервера.".to_owned())?;
        return save_response(response, key).map(OAuthCompletion::Authenticated);
    }

    if value.get("registration_required").and_then(Value::as_bool) == Some(true) {
        return Ok(OAuthCompletion::RegistrationRequired(
            registration_required_from_value(&value),
        ));
    }

    if kind == "linked" || value.get("linked").and_then(Value::as_bool) == Some(true) {
        return Ok(OAuthCompletion::Linked);
    }

    Err("Сервер вернул неизвестный результат входа через Google.".to_owned())
}

fn registration_required_from_value(value: &Value) -> OAuthRegistrationRequired {
    let details = value
        .get("registration")
        .or_else(|| value.get("registration_required"))
        .unwrap_or(value);

    OAuthRegistrationRequired {
        registration_token: string_field(
            details,
            &["registration_token", "registrationToken", "handoff_code"],
        )
        .unwrap_or_default(),
        email: string_field(details, &["email", "provider_email"]),
        suggested_nickname: string_field(
            details,
            &["suggested_nickname", "nickname", "display_name", "name"],
        ),
    }
}

fn string_field(value: &Value, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|name| value.get(*name).and_then(Value::as_str))
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

async fn parse_linked_accounts(response: reqwest::Response) -> Result<Vec<LinkedAccount>, String> {
    let value = response
        .json::<Value>()
        .await
        .map_err(|_| "Не удалось прочитать ответ сервера.".to_owned())?;

    if let Ok(accounts) = serde_json::from_value::<Vec<LinkedAccount>>(value.clone()) {
        return Ok(accounts);
    }

    let accounts = value
        .get("accounts")
        .or_else(|| value.get("linked_accounts"))
        .cloned()
        .unwrap_or(Value::Null);

    serde_json::from_value::<Vec<LinkedAccount>>(accounts)
        .map_err(|_| "Не удалось прочитать список связанных аккаунтов.".to_owned())
}

async fn post_json<T>(path: &str, request: &T) -> Result<AuthResponse, String>
where
    T: serde::Serialize,
{
    let response = post(path)
        .json(request)
        .send()
        .await
        .map_err(|_| NETWORK_ERROR_MESSAGE.to_owned())?;

    if response.status().is_success() {
        response
            .json::<AuthResponse>()
            .await
            .map_err(|_| "Не удалось прочитать ответ сервера.".to_owned())
    } else {
        Err(read_error(response).await)
    }
}

async fn post_empty<T>(path: &str, request: &T) -> Result<(), String>
where
    T: serde::Serialize,
{
    let response = post(path)
        .json(request)
        .send()
        .await
        .map_err(|_| "Не удалось связаться с сервером.".to_owned())?;

    if response.status().is_success() {
        Ok(())
    } else {
        Err(read_error(response).await)
    }
}

fn save_response(response: AuthResponse, key: &AuthVerificationKey) -> Result<AuthUser, String> {
    jwt::verify(&response.access_token, key).map_err(|error| error.to_string())?;
    storage::save(&response.access_token, &response.refresh_token);
    Ok(response.user)
}

pub(crate) async fn read_error(response: reqwest::Response) -> String {
    response
        .json::<ApiError>()
        .await
        .map(|error| error.message)
        .unwrap_or_else(|_| "Не удалось выполнить запрос. Попробуй еще раз.".to_owned())
}

#[cfg(test)]
mod tests;
