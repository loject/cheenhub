#![warn(missing_docs)]
//! Точка входа бэкенда CheenHub.

mod config;
mod db;
mod features;
mod http;
mod lifecycle;
mod realtime;
mod state;
mod telemetry;

use anyhow::Context;
use std::{path::Path, sync::Arc};
use tokio::net::TcpListener;
use tracing::info;

type Stores = (
    Arc<dyn features::auth::infrastructure::AuthStore>,
    Arc<dyn features::host_settings::infrastructure::HostSettingsStore>,
    Arc<dyn features::servers::infrastructure::ServerStore>,
    Arc<features::server_layout::infrastructure::LayoutStore>,
    Arc<dyn features::server_subscriptions::infrastructure::ServerSubscriptionStore>,
    Arc<dyn features::social::infrastructure::SocialStore>,
    Arc<dyn features::text_chat::infrastructure::TextChatStore>,
    Arc<dyn features::text_chat::infrastructure::ChatAttachmentObjectStore>,
    Arc<dyn features::images::infrastructure::ImageStore>,
    Arc<features::push_notifications::application::PushNotifications>,
);

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    let config = config::AppConfig::from_env()?;
    let host_logs = telemetry::init(&config.log_filter)?;

    let address = config.socket_addr()?;
    let listener = TcpListener::bind(address)
        .await
        .with_context(|| format!("failed to bind backend listener at {address}"))?;
    let auth_keys = features::auth::security::keys::AuthKeys::from_config(
        &config.jwt_private_key_base64,
        config.jwt_key_id.clone(),
    )?;
    let chat_attachment_object_store: Arc<
        dyn features::text_chat::infrastructure::ChatAttachmentObjectStore,
    > = match &config.chat_images_s3 {
        Some(s3_config) => {
            tracing::info!(
                bucket = %s3_config.bucket,
                endpoint = %s3_config.endpoint,
                region = %s3_config.region,
                force_path_style = s3_config.force_path_style,
                "configured chat image S3 storage"
            );
            Arc::new(
                features::text_chat::infrastructure::S3ChatAttachmentObjectStore::from_config(
                    s3_config,
                )
                .await,
            )
        }
        None => {
            tracing::warn!(
                missing_env = ?[
                    "CHAT_IMAGES_S3_ENDPOINT",
                    "CHAT_IMAGES_S3_REGION",
                    "CHAT_IMAGES_S3_BUCKET",
                    "CHAT_IMAGES_S3_ACCESS_KEY_ID",
                    "CHAT_IMAGES_S3_SECRET_ACCESS_KEY",
                ],
                "chat image uploads are disabled until S3 storage is configured"
            );
            Arc::new(features::text_chat::infrastructure::DisabledChatAttachmentObjectStore)
        }
    };
    let (
        auth_store,
        host_settings_store,
        server_store,
        layout_store,
        subscription_store,
        social_store,
        text_chat_store,
        chat_attachment_object_store,
        image_store,
        push_notifications,
    ): Stores = match config.auth_store {
        config::AuthStoreConfig::Postgres => {
            let database = db::connect(&config.database_url).await?;
            let auth_store = Arc::new(features::auth::infrastructure::PostgresAuthStore::new(
                database.clone(),
            ));
            tokio::spawn(features::auth::application::run_desktop_oauth_cleanup(
                auth_store.clone(),
            ));
            let layout_store = Arc::new(
                features::server_layout::infrastructure::LayoutStore::postgres(database.clone())
                    .await?,
            );
            tokio::spawn(features::server_layout::run_receipt_cleanup(
                layout_store.clone(),
            ));
            let fcm = match config.fcm_service_account_path.as_deref() {
                Some(path) => {
                    tracing::info!(credential_path = %path, "configured FCM HTTP v1 delivery");
                    Some(
                        features::push_notifications::FcmClient::from_service_account_file(
                            std::path::Path::new(path),
                        )?,
                    )
                }
                None => {
                    tracing::warn!(
                        missing_env = "FCM_SERVICE_ACCOUNT_PATH",
                        "FCM delivery is disabled; push registrations and queued deliveries remain available"
                    );
                    None
                }
            };
            let push_notifications = Arc::new(
                features::push_notifications::application::PushNotifications::postgres(
                    features::push_notifications::infrastructure::PostgresPushStore::new(
                        database.clone(),
                    ),
                    fcm,
                    auth_store.clone(),
                ),
            );
            (
                auth_store,
                Arc::new(
                    features::host_settings::infrastructure::PostgresHostSettingsStore::new(
                        database.clone(),
                    ),
                ),
                Arc::new(features::servers::infrastructure::PostgresServerStore::new(
                    database.clone(),
                )),
                layout_store,
                Arc::new(features::server_subscriptions::infrastructure::PostgresServerSubscriptionStore::new(
                    database.clone(),
                )),
                Arc::new(features::social::infrastructure::PostgresSocialStore::new(
                    database.clone(),
                )),
                Arc::new(
                    features::text_chat::infrastructure::PostgresTextChatStore::new(
                        database.clone(),
                    ),
                ),
                chat_attachment_object_store.clone(),
                Arc::new(features::images::infrastructure::PostgresImageStore::new(
                    database.clone(),
                )),
                push_notifications,
            )
        }
        config::AuthStoreConfig::InMemory => {
            let auth_store: Arc<dyn features::auth::infrastructure::AuthStore> =
                Arc::new(features::auth::infrastructure::InMemoryAuthStore::default());
            let push_notifications = Arc::new(
                features::push_notifications::application::PushNotifications::disabled(
                    auth_store.clone(),
                ),
            );
            (
                auth_store,
                Arc::new(
                    features::host_settings::infrastructure::InMemoryHostSettingsStore::default(),
                ),
                Arc::new(features::servers::infrastructure::InMemoryServerStore::default()),
                Arc::new(Default::default()),
                Arc::new(features::server_subscriptions::infrastructure::InMemoryServerSubscriptionStore::default()),
                Arc::new(features::social::infrastructure::InMemorySocialStore::default()),
                Arc::new(features::text_chat::infrastructure::InMemoryTextChatStore::default()),
                chat_attachment_object_store,
                Arc::new(features::images::infrastructure::InMemoryImageStore::default()),
                push_notifications,
            )
        }
    };
    let realtime_tls = realtime::ensure_tls_config(
        config.webtransport_tls_cert_path.as_deref(),
        config.webtransport_tls_key_path.as_deref(),
    )?;

    let auth_mailer: Arc<dyn features::auth::email::AuthMailer> = Arc::new(
        features::host_settings::email_delivery::DynamicAuthMailer::new(
            host_settings_store.clone(),
            config.google_oauth_client_id.clone(),
            config.google_oauth_client_secret.clone(),
        ),
    );
    tracing::info!(
        gmail_oauth_client_id_fallback_configured = config.google_oauth_client_id.is_some(),
        gmail_oauth_client_secret_fallback_configured = config.google_oauth_client_secret.is_some(),
        "auth email transport will be selected dynamically from host settings"
    );
    if config.enable_temporary_subscriptions_api {
        tracing::info!(
            env_var = "CHEENHUB_ENABLE_TEMPORARY_SUBSCRIPTIONS_API",
            "temporary subscriptions REST API is enabled; unpaid subscription creation and cancellation are reachable until the flag is turned off"
        );
    }
    let host_metrics = Arc::new(
        features::host_settings::metrics_monitor::HostMetricsMonitor::new(
            config.metrics_proxy_url.clone(),
        ),
    );

    let state = state::AppState {
        auth_store,
        auth_mailer,
        host_settings_store,
        host_metrics: host_metrics.clone(),
        host_logs,
        server_store,
        layout_store,
        layout_admission: Arc::new(Default::default()),
        subscription_store,
        server_quality_changes: Arc::new(Default::default()),
        social_store,
        text_chat_store,
        chat_attachment_object_store,
        image_store,
        push_notifications: push_notifications.clone(),
        image_processing_queue: Arc::new(tokio::sync::Semaphore::new(1)),
        contact_pair_guards: Arc::new(Default::default()),
        voice_presence_store: Arc::new(
            features::voice_chat::infrastructure::InMemoryVoicePresenceStore::default(),
        ),
        voice_room_invite_store: Arc::new(
            crate::features::voice_chat::infrastructure::InMemoryVoiceRoomInviteStore::default(),
        ),
        direct_call_store: Arc::new(
            features::voice_chat::infrastructure::InMemoryDirectCallStore::default(),
        ),
        typing_store: Arc::new(features::typing::InMemoryTypingStore::default()),
        realtime_hub: Arc::new(realtime::hub::RealtimeHub::default()),
        auth_keys,
        access_token_lifetime_minutes: config.access_token_lifetime_minutes,
        refresh_token_lifetime_days: config.refresh_token_lifetime_days,
        google_oauth_client_id: config.google_oauth_client_id.clone(),
        google_oauth_client_secret: config.google_oauth_client_secret.clone(),
        google_oauth_redirect_uri: config.google_oauth_redirect_uri.clone(),
        cheenhub_client_base_url: config.cheenhub_client_base_url.clone(),
        cheenhub_api_base_url: config.cheenhub_api_base_url.clone(),
        oauth_state_lifetime_minutes: config.oauth_state_lifetime_minutes,
        oauth_handoff_lifetime_minutes: config.oauth_handoff_lifetime_minutes,
        oauth_registration_lifetime_minutes: config.oauth_registration_lifetime_minutes,
        password_reset_token_lifetime_minutes: config.password_reset_token_lifetime_minutes,
    };
    features::social::presence::spawn_presence_updates(state.clone()).await;
    let app = http::router(state.clone(), config.enable_temporary_subscriptions_api);
    features::host_settings::log_settings::restore(&state).await;
    let host_activity_monitor = Arc::new(
        features::host_settings::activity_monitor::HostActivityMonitor::new(state.clone()),
    );
    tokio::spawn(features::auth::application::run_account_deletion_worker(
        state.clone(),
    ));
    features::typing::spawn_expiry_sweeper(state.clone()).await;
    if push_notifications.worker_enabled() {
        tokio::spawn(push_notifications.run_delivery_worker());
    }
    tokio::spawn(host_metrics.run());
    tokio::spawn(host_activity_monitor.run());
    let lifecycle = lifecycle::lifecycle();
    tokio::spawn(async move {
        lifecycle::wait_for_shutdown_signal().await;
        lifecycle.begin_draining();
    });

    let realtime_state = state.clone();
    let realtime_address = config.webtransport_socket_addr()?;
    let realtime_server = realtime::bind(
        realtime_address,
        &realtime_tls.cert_path,
        &realtime_tls.key_path,
    )?;
    // Дополнительный HTTPS слушает отдельный TCP-порт, не меняя HTTP/QUIC.
    let https_listener = match config.https_socket_addr()? {
        Some(https_address) => Some(
            http::https::start(
                https_address,
                &realtime_tls.cert_path,
                &realtime_tls.key_path,
                app.clone(),
            )
            .await?,
        ),
        None => None,
    };
    let edge_task = match config.edge_socket_addr()? {
        Some(edge_address) => Some(
            http::edge::start(
                edge_address,
                &config.cheenhub_api_base_url,
                Path::new(&config.backend_acme_webroot),
            )
            .await?,
        ),
        None => None,
    };
    let realtime_task = tokio::spawn(async move {
        realtime::serve(
            realtime_state,
            realtime_address,
            realtime_server,
            realtime_tls,
            config.webtransport_tls_reload_interval_seconds,
        )
        .await
    });

    info!(%address, "backend listening");
    let http_app = if config.backend_https_port.is_some() {
        tracing::info!(%address, "HTTP listener redirects all requests to HTTPS");
        http::edge::redirect_router(&config.cheenhub_api_base_url)?
    } else {
        app
    };
    let http_result = axum::serve(listener, http_app)
        .with_graceful_shutdown(lifecycle.wait_for_draining())
        .await
        .context("backend server stopped with an error");
    // Ошибка HTTP также завершает realtime до уничтожения runtime.
    lifecycle.begin_draining();
    let edge_result = match edge_task {
        Some(task) => task.await.context("edge HTTP listener task failed")?,
        None => Ok(()),
    };
    let https_result = match https_listener {
        Some(listener) => listener.shutdown().await,
        None => Ok(()),
    };
    let realtime_result = lifecycle::finish_realtime(realtime_task).await;
    http_result?;
    edge_result?;
    https_result?;
    realtime_result
}
