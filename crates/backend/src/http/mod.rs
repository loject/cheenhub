//! Настройка HTTP-роутера.

mod api;
mod body_limit;
mod documents;
pub(crate) mod edge;
pub(crate) mod https;
mod landing;
mod pwa_files;
mod service_worker;
mod static_files;
mod trace;

use std::path::Path;

use axum::{
    Router,
    http::{HeaderValue, Method, Uri, header, request::Parts},
    routing::get,
};
use tower_http::{
    cors::{AllowOrigin, CorsLayer, ExposeHeaders},
    trace::TraceLayer,
};

use crate::features::server_subscriptions::TEMPORARY_API_HEADER;
use crate::state::AppState;

/// Собирает HTTP-роутер бэкенда.
pub(crate) fn router(state: AppState, enable_temporary_subscriptions_api: bool) -> Router {
    let cors = cors_layer(
        &state.cheenhub_client_base_url,
        enable_temporary_subscriptions_api,
    );

    let router = Router::new()
        // Служебный маршрут лежит вне /api, чтобы его нельзя было спутать с
        // продуктовым API: он отвечает только о готовности процесса.
        .route("/health", get(api::health))
        .nest("/api", api::router(enable_temporary_subscriptions_api))
        .fallback(api::not_found);
    mount_static_site(router, Path::new("web-public"))
        .with_state(state)
        .layer(body_limit::layer())
        .layer(axum::middleware::from_fn(body_limit::log_rejection))
        .layer(cors)
        .layer(TraceLayer::new_for_http().make_span_with(trace::request_span))
}

// Единый порядок подключения статических маршрутов для сервера и HTTP-тестов.
fn mount_static_site<S>(router: Router<S>, directory: &Path) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let router = static_files::mount_index(router, directory);
    let router = documents::mount_documents(router, directory);
    let router = pwa_files::mount_pwa_files(router, directory);
    let router = landing::mount_landing(router, directory);
    let router = service_worker::mount_service_worker(router, directory);
    static_files::mount_asset_dirs(router, directory)
}

#[cfg(test)]
mod tests;

/// Строит CORS-слой.
fn cors_layer(client_base_url: &str, enable_temporary_subscriptions_api: bool) -> CorsLayer {
    let configured_origin = match client_base_url.trim_end_matches('/').parse::<HeaderValue>() {
        Ok(origin) => Some(origin),
        Err(error) => {
            tracing::error!(
                %error,
                client_base_url,
                "invalid CHEENHUB_CLIENT_BASE_URL; ignoring configured client origin"
            );
            None
        }
    };

    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(
            move |origin: &HeaderValue, _request_parts: &Parts| {
                if configured_origin.as_ref() == Some(origin) {
                    return true;
                }

                is_allowed_lan_origin(origin)
            },
        ))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
        .expose_headers(ExposeHeaders::list(
            enable_temporary_subscriptions_api.then_some(TEMPORARY_API_HEADER),
        ))
}

/// Проверяет origin вида:
/// http://192.168.1.123:3000
/// http://192.168.2.50:8080
/// http://127.0.0.1:5173
/// https://127.0.0.1:5173
fn is_allowed_lan_origin(origin: &HeaderValue) -> bool {
    let Ok(origin) = origin.to_str() else {
        return false;
    };

    let Ok(uri) = origin.parse::<Uri>() else {
        return false;
    };

    let Some(scheme) = uri.scheme_str() else {
        return false;
    };

    if scheme != "http" && scheme != "https" {
        return false;
    }

    let Some(host) = uri.host() else {
        return false;
    };

    host == "127.0.0.1" || host.starts_with("192.168.1.") || host.starts_with("192.168.2.")
}
