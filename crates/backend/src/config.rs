//! Конфигурация бэкенда на основе переменных окружения.

use std::{env, net::SocketAddr};

use anyhow::{Context, anyhow};
use url::Url;

/// Конфигурация сервиса бэкенда во время выполнения.
#[derive(Debug, Clone)]
pub(crate) struct AppConfig {
    /// Строка подключения к Postgres.
    pub(crate) database_url: String,
    /// Хост-адрес, используемый HTTP-слушателем.
    pub(crate) backend_host: String,
    /// Порт, используемый HTTP-слушателем.
    pub(crate) backend_port: u16,
    /// Дополнительный HTTPS TCP-порт; без него слушатель отключён.
    pub(crate) backend_https_port: Option<u16>,
    /// UDP-порт WebTransport; по умолчанию совпадает с `BACKEND_PORT`.
    pub(crate) webtransport_port: u16,
    /// Дополнительный HTTP edge порт; по умолчанию отключён.
    pub(crate) backend_edge_http_port: Option<u16>,
    /// Путь к webroot Certbot для проверок ACME HTTP-01.
    pub(crate) backend_acme_webroot: String,
    /// Фильтр трассировки, используемый `tracing-subscriber`.
    pub(crate) log_filter: String,
    /// Base64-кодированный seed приватного ключа Ed25519 для подписи Access JWT.
    pub(crate) jwt_private_key_base64: String,
    /// Активный идентификатор ключа Access JWT.
    pub(crate) jwt_key_id: String,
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
    /// Базовый URL браузерного клиента после обратных вызовов OAuth.
    pub(crate) cheenhub_client_base_url: String,
    /// Производный публичный базовый URL REST API для сгенерированных ссылок на ресурсы.
    pub(crate) cheenhub_api_base_url: String,
    /// Время жизни состояния OAuth в минутах.
    pub(crate) oauth_state_lifetime_minutes: i64,
    /// Время жизни передачи OAuth в минутах.
    pub(crate) oauth_handoff_lifetime_minutes: i64,
    /// Время жизни намерения регистрации OAuth в минутах.
    pub(crate) oauth_registration_lifetime_minutes: i64,
    /// Время жизни токена сброса пароля в минутах.
    pub(crate) password_reset_token_lifetime_minutes: i64,
    /// Бэкенд хранения аутентификации.
    pub(crate) auth_store: AuthStoreConfig,
    /// Необязательный путь к PEM-сертификату, используемый слушателем WebTransport.
    pub(crate) webtransport_tls_cert_path: Option<String>,
    /// Необязательный путь к PEM-приватному ключу, используемый слушателем WebTransport.
    pub(crate) webtransport_tls_key_path: Option<String>,
    /// Интервал проверки обновления TLS WebTransport в секундах.
    pub(crate) webtransport_tls_reload_interval_seconds: u64,
    /// Необязательная конфигурация S3-совместимого объектного хранилища для изображений чата.
    pub(crate) chat_images_s3: Option<S3Config>,
    /// Путь к внешнему JSON service account для FCM HTTP v1.
    pub(crate) fcm_service_account_path: Option<String>,
    /// Внутренний URL изолированного proxy системных метрик.
    pub(crate) metrics_proxy_url: Option<String>,
    /// Разрешает временные REST-эндпоинты подписок сервера.
    ///
    /// По умолчанию выключен: временные эндпоинты создают и отменяют
    /// активные подписки без реальной оплаты, поэтому доступны только
    /// явным включением переменной окружения.
    pub(crate) enable_temporary_subscriptions_api: bool,
}

/// Конфигурация S3-совместимого объектного хранилища.
#[derive(Debug, Clone)]
pub(crate) struct S3Config {
    /// URL эндпоинта S3 API.
    pub(crate) endpoint: String,
    /// Регион подписи S3.
    pub(crate) region: String,
    /// S3 bucket для хранения объектов изображений чата.
    pub(crate) bucket: String,
    /// ID ключа доступа.
    pub(crate) access_key_id: String,
    /// Секретный ключ доступа.
    pub(crate) secret_access_key: String,
    /// Принудительно использовать адресацию в стиле пути.
    pub(crate) force_path_style: bool,
}

/// Конфигурация бэкенда хранения аутентификации.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthStoreConfig {
    /// Хранит состояние аутентификации в Postgres.
    Postgres,
    /// Хранит состояние аутентификации в памяти процесса.
    InMemory,
}

impl AppConfig {
    /// Загружает конфигурацию бэкенда из окружения процесса.
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        let backend_port = optional("BACKEND_PORT", "3000")
            .parse()
            .context("BACKEND_PORT must be a valid u16 port")?;
        let webtransport_port = parse_webtransport_port(
            optional_non_empty("WEBTRANSPORT_PORT").as_deref(),
            backend_port,
        )?;
        let backend_https_port = parse_https_port(
            optional_non_empty("BACKEND_HTTPS_PORT").as_deref(),
            backend_port,
        )?;
        let backend_edge_http_port = parse_edge_http_port(
            optional_non_empty("BACKEND_EDGE_HTTP_PORT").as_deref(),
            backend_port,
            backend_https_port,
        )?;
        Ok(Self {
            database_url: required("DATABASE_URL")?,
            backend_host: optional("BACKEND_HOST", "127.0.0.1"),
            backend_port,
            backend_https_port,
            webtransport_port,
            backend_edge_http_port,
            backend_acme_webroot: optional("BACKEND_ACME_WEBROOT", "/var/www/certbot"),
            log_filter: optional("RUST_LOG", "cheenhub_backend=debug,tower_http=debug,info"),
            jwt_private_key_base64: required("JWT_ED25519_PRIVATE_KEY_BASE64")?,
            jwt_key_id: required("JWT_KEY_ID")?,
            access_token_lifetime_minutes: positive_i64("ACCESS_TOKEN_LIFETIME_MINUTES")?,
            refresh_token_lifetime_days: positive_i64("REFRESH_TOKEN_LIFETIME_DAYS")?,
            google_oauth_client_id: optional_non_empty("GOOGLE_OAUTH_CLIENT_ID"),
            google_oauth_client_secret: optional_non_empty("GOOGLE_OAUTH_CLIENT_SECRET"),
            google_oauth_redirect_uri: optional_non_empty("GOOGLE_OAUTH_REDIRECT_URI"),
            cheenhub_client_base_url: optional("CHEENHUB_CLIENT_BASE_URL", "http://127.0.0.1:8081"),
            cheenhub_api_base_url: api_base_url(&optional(
                "CHEENHUB_BASE_URL",
                "http://127.0.0.1:3000",
            ))?,
            oauth_state_lifetime_minutes: optional_positive_i64(
                "OAUTH_STATE_LIFETIME_MINUTES",
                10,
            )?,
            oauth_handoff_lifetime_minutes: optional_positive_i64(
                "OAUTH_HANDOFF_LIFETIME_MINUTES",
                5,
            )?,
            oauth_registration_lifetime_minutes: optional_positive_i64(
                "OAUTH_REGISTRATION_LIFETIME_MINUTES",
                15,
            )?,
            password_reset_token_lifetime_minutes: optional_positive_i64(
                "PASSWORD_RESET_TOKEN_LIFETIME_MINUTES",
                30,
            )?,
            auth_store: auth_store_config(&optional("AUTH_STORE", "postgres"))?,
            webtransport_tls_cert_path: env::var("WEBTRANSPORT_TLS_CERT_PATH").ok(),
            webtransport_tls_key_path: env::var("WEBTRANSPORT_TLS_KEY_PATH").ok(),
            webtransport_tls_reload_interval_seconds: optional_reload_interval_seconds(
                "WEBTRANSPORT_TLS_RELOAD_INTERVAL_SECONDS",
                5,
            )?,
            chat_images_s3: optional_s3_config()?,
            fcm_service_account_path: env::var("FCM_SERVICE_ACCOUNT_PATH")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            metrics_proxy_url: optional_non_empty("CHEENHUB_METRICS_PROXY_URL"),
            enable_temporary_subscriptions_api: temporary_subscriptions_api_enabled()?,
        })
    }

    /// Возвращает socket address, используемый HTTP-слушателем.
    ///
    /// IPv6-хост оборачивается в скобки: без них `::` + порт не парсится.
    /// Нужен, чтобы можно было слушать dual-stack через `[::]` и принимать
    /// подключения и по IPv4, и по IPv6.
    pub(crate) fn socket_addr(&self) -> anyhow::Result<SocketAddr> {
        socket_addr_from(&self.backend_host, self.backend_port)
    }

    /// Возвращает адрес дополнительного HTTPS TCP-слушателя, если он включён.
    ///
    /// Привязка использует тот же `BACKEND_HOST`, что и HTTP.
    pub(crate) fn https_socket_addr(&self) -> anyhow::Result<Option<SocketAddr>> {
        self.backend_https_port
            .map(|port| socket_addr_from(&self.backend_host, port))
            .transpose()
    }

    /// Возвращает UDP-адрес WebTransport отдельно от TCP-слушателей.
    ///
    /// Без `WEBTRANSPORT_PORT` использует тот же номер, что и `BACKEND_PORT`.
    pub(crate) fn webtransport_socket_addr(&self) -> anyhow::Result<SocketAddr> {
        socket_addr_from(&self.backend_host, self.webtransport_port)
    }

    /// Возвращает отдельный HTTP edge адрес, если он включён.
    pub(crate) fn edge_socket_addr(&self) -> anyhow::Result<Option<SocketAddr>> {
        self.backend_edge_http_port
            .map(|port| socket_addr_from(&self.backend_host, port))
            .transpose()
    }
}

fn parse_https_port(value: Option<&str>, http_port: u16) -> anyhow::Result<Option<u16>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let port: u16 = value
        .parse()
        .context("BACKEND_HTTPS_PORT must be a valid u16 port")?;
    if port == 0 || port == http_port {
        return Err(anyhow!(
            "BACKEND_HTTPS_PORT must be nonzero and different from BACKEND_PORT"
        ));
    }
    Ok(Some(port))
}

fn parse_edge_http_port(
    value: Option<&str>,
    backend_port: u16,
    https_port: Option<u16>,
) -> anyhow::Result<Option<u16>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let port: u16 = value
        .parse()
        .context("BACKEND_EDGE_HTTP_PORT must be a valid u16 port")?;
    if port == 0 || port == backend_port || Some(port) == https_port {
        return Err(anyhow!(
            "BACKEND_EDGE_HTTP_PORT must be nonzero and distinct from existing ports"
        ));
    }
    if https_port.is_none() {
        return Err(anyhow!(
            "BACKEND_EDGE_HTTP_PORT requires BACKEND_HTTPS_PORT"
        ));
    }
    Ok(Some(port))
}

fn parse_webtransport_port(value: Option<&str>, backend_port: u16) -> anyhow::Result<u16> {
    let Some(value) = value else {
        return Ok(backend_port);
    };
    let port: u16 = value
        .parse()
        .context("WEBTRANSPORT_PORT must be a valid u16 port")?;
    if port == 0 {
        return Err(anyhow!("WEBTRANSPORT_PORT must be nonzero"));
    }
    Ok(port)
}

/// Собирает socket address из хоста и порта, оборачивая IPv6-хост в скобки.
fn socket_addr_from(host: &str, port: u16) -> anyhow::Result<SocketAddr> {
    let host = host.trim();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    // IPv6-литерал содержит двоеточия, поэтому его нужно закрыть скобками.
    let address = if bare.contains(':') {
        format!("[{bare}]:{port}")
    } else {
        format!("{bare}:{port}")
    };
    address.parse().with_context(|| {
        format!("BACKEND_HOST and BACKEND_PORT must form a valid socket address: {address}")
    })
}

fn api_base_url(base_url: &str) -> anyhow::Result<String> {
    let mut url = Url::parse(base_url)
        .with_context(|| "CHEENHUB_BASE_URL must contain a valid absolute URL")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(anyhow!(
            "CHEENHUB_BASE_URL must use the http or https scheme"
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(anyhow!("CHEENHUB_BASE_URL must not contain credentials"));
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err(anyhow!(
            "CHEENHUB_BASE_URL must contain only a scheme, host, and optional port"
        ));
    }

    url.set_path("/api");
    Ok(url.to_string().trim_end_matches('/').to_owned())
}

fn required(key: &str) -> anyhow::Result<String> {
    env::var(key).map_err(|_| anyhow!("missing required environment variable {key}"))
}

fn optional(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_owned())
}

fn optional_non_empty(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn positive_i64(key: &str) -> anyhow::Result<i64> {
    let value = required(key)?;
    let parsed = value
        .parse()
        .with_context(|| format!("{key} must be a valid i64"))?;
    if parsed <= 0 {
        return Err(anyhow!("{key} must be greater than zero"));
    }

    Ok(parsed)
}

fn optional_positive_i64(key: &str, default: i64) -> anyhow::Result<i64> {
    let value = env::var(key).unwrap_or_else(|_| default.to_string());
    let parsed = value
        .parse()
        .with_context(|| format!("{key} must be a valid i64"))?;
    if parsed <= 0 {
        return Err(anyhow!("{key} must be greater than zero"));
    }

    Ok(parsed)
}

fn optional_reload_interval_seconds(key: &str, default: u64) -> anyhow::Result<u64> {
    let value = env::var(key).unwrap_or_else(|_| default.to_string());
    let parsed: u64 = value
        .parse()
        .with_context(|| format!("{key} must be a valid unsigned integer"))?;
    if !(1..=3600).contains(&parsed) {
        return Err(anyhow!("{key} must be between 1 and 3600 seconds"));
    }

    Ok(parsed)
}

fn auth_store_config(value: &str) -> anyhow::Result<AuthStoreConfig> {
    match value.trim().to_lowercase().as_str() {
        "postgres" => Ok(AuthStoreConfig::Postgres),
        "inmemory" | "in-memory" => Ok(AuthStoreConfig::InMemory),
        _ => Err(anyhow!("AUTH_STORE must be either postgres or inmemory")),
    }
}

fn optional_s3_config() -> anyhow::Result<Option<S3Config>> {
    let keys = [
        "CHAT_IMAGES_S3_ENDPOINT",
        "CHAT_IMAGES_S3_REGION",
        "CHAT_IMAGES_S3_BUCKET",
        "CHAT_IMAGES_S3_ACCESS_KEY_ID",
        "CHAT_IMAGES_S3_SECRET_ACCESS_KEY",
    ];
    let present = keys
        .iter()
        .filter(|key| {
            env::var(key)
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false)
        })
        .count();
    if present == 0 {
        return Ok(None);
    }
    if present != keys.len() {
        return Err(anyhow!(
            "chat image S3 storage is partially configured; set all of {}",
            keys.join(", ")
        ));
    }

    Ok(Some(S3Config {
        endpoint: required("CHAT_IMAGES_S3_ENDPOINT")?,
        region: required("CHAT_IMAGES_S3_REGION")?,
        bucket: required("CHAT_IMAGES_S3_BUCKET")?,
        access_key_id: required("CHAT_IMAGES_S3_ACCESS_KEY_ID")?,
        secret_access_key: required("CHAT_IMAGES_S3_SECRET_ACCESS_KEY")?,
        force_path_style: optional_bool("CHAT_IMAGES_S3_FORCE_PATH_STYLE", true)?,
    }))
}

fn optional_bool(key: &str, default: bool) -> anyhow::Result<bool> {
    let value = env::var(key).unwrap_or_else(|_| default.to_string());
    parse_bool_flag(key, &value)
}

/// Парсит булево значение флага конфигурации.
fn parse_bool_flag(key: &str, value: &str) -> anyhow::Result<bool> {
    match value.trim().to_lowercase().as_str() {
        "true" | "1" | "yes" | "y" => Ok(true),
        "false" | "0" | "no" | "n" => Ok(false),
        _ => Err(anyhow!("{key} must be a boolean")),
    }
}

/// Считывает флаг временного REST API подписок сервера.
///
/// По умолчанию флаг выключен; включается только явным булевым значением.
/// Отсутствие или пустое значение соответствует выключенному флагу.
fn temporary_subscriptions_api_enabled() -> anyhow::Result<bool> {
    let raw = env::var("CHEENHUB_ENABLE_TEMPORARY_SUBSCRIPTIONS_API").ok();
    parse_temporary_subscriptions_api_enabled(raw.as_deref())
}

/// Парсит флаг временного REST API подписок сервера по сырому значению окружения.
///
/// Отсутствие или пустое значение равно выключенному флагу.
fn parse_temporary_subscriptions_api_enabled(raw: Option<&str>) -> anyhow::Result<bool> {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(false);
    };
    parse_bool_flag("CHEENHUB_ENABLE_TEMPORARY_SUBSCRIPTIONS_API", raw)
}

#[cfg(test)]
mod tests;
