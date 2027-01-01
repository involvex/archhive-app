use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{ConnectInfo, Extension, Path, Query, State},
    http::{header, HeaderValue, Method, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::oneshot;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct ApiState {
    app: Arc<AppState>,
    /// Primary host / loopback token (admin). Kept for QR, media `?token=`, and
    /// loopback-only acceptance.
    token: String,
    /// All active credentials (primary + labeled scoped tokens).
    auth_snapshot: LanAuthSnapshot,
    lan_auth_enabled: bool,
    /// Bound to 127.0.0.1 only (mobile on-device engine), not a LAN host.
    loopback: bool,
    /// Per token-label + client IP limiter for download-queue mutations.
    queue_limiter: Arc<rate_limit::QueueRateLimiter>,
}

/// Caller identity stored after LAN auth so the audit middleware can log it
/// without writing the bearer secret.
#[derive(Clone)]
struct LanCaller {
    label: String,
    scope: String,
}

#[derive(Deserialize)]
struct BrowseParams {
    kind: String,
    slug: String,
    page: Option<u32>,
    orientation: Option<String>,
    sort: Option<String>,
    period: Option<String>,
    duration: Option<String>,
    quality: Option<String>,
    include: Option<String>,
    exclude: Option<String>,
    tag: Option<String>,
    country: Option<String>,
}

#[derive(Deserialize)]
struct QueueBody {
    url: String,
    adapter: Option<String>,
    title: Option<String>,
}

#[derive(Deserialize, Default)]
struct ScenesQuery {
    q: Option<String>,
    sort: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
    /// 1-based page alias (R16). Combined with `per_page` → LIMIT/OFFSET.
    page: Option<i64>,
    /// Page size alias for `limit` (R16).
    per_page: Option<i64>,
    min_duration: Option<u32>,
    max_duration: Option<u32>,
    /// Single tag name (or comma-separated) → `SceneFilter.tag_names` (R16).
    tag: Option<String>,
    /// Single performer name (or comma-separated) → `SceneFilter.performer_names` (R16).
    performer: Option<String>,
    min_rating: Option<u8>,
    hide_watched: Option<bool>,
    cup_size: Option<String>,
    hair_color: Option<String>,
    max_content_rating: Option<String>,
}

/// Resolve LIMIT/OFFSET from either classic `limit`/`offset` or `page`/`per_page` aliases.
fn scenes_limit_offset(q: &ScenesQuery) -> (Option<i64>, Option<i64>) {
    if q.page.is_some() || q.per_page.is_some() {
        let per = q.per_page.or(q.limit).unwrap_or(100).clamp(1, 200);
        let page = q.page.unwrap_or(1).max(1);
        // Explicit `offset` still wins when provided alongside page aliases.
        let offset = q.offset.unwrap_or_else(|| (page - 1) * per);
        (Some(per), Some(offset))
    } else {
        (q.limit, q.offset)
    }
}

fn split_csv_names(raw: Option<&str>) -> Vec<String> {
    raw.map(|s| {
        s.split(',')
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

fn scenes_query_wants_filter(q: &ScenesQuery) -> bool {
    q.min_duration.is_some()
        || q.max_duration.is_some()
        || q.min_rating.is_some()
        || q.hide_watched == Some(true)
        || !split_csv_names(q.tag.as_deref()).is_empty()
        || !split_csv_names(q.performer.as_deref()).is_empty()
        || q.cup_size.as_deref().is_some_and(|s| !s.trim().is_empty())
        || q.hair_color
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        || q.max_content_rating
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
}

fn scene_filter_from_query(q: &ScenesQuery) -> crate::models::SceneFilter {
    crate::models::SceneFilter {
        min_duration: q.min_duration,
        max_duration: q.max_duration,
        min_rating: q.min_rating,
        hide_watched: q.hide_watched.unwrap_or(false),
        tag_names: split_csv_names(q.tag.as_deref()),
        performer_names: split_csv_names(q.performer.as_deref()),
        performer_cup: q
            .cup_size
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        performer_hair: q
            .hair_color
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        max_content_rating: q
            .max_content_rating
            .as_deref()
            .map(crate::models::ContentRating::parse),
        ..Default::default()
    }
}

#[derive(Deserialize)]
struct DeleteSceneQuery {
    delete_files: Option<bool>,
}

#[derive(Deserialize)]
struct CategoriesQuery {
    orientation: Option<String>,
}

#[derive(Deserialize)]
struct GetLogsQuery {
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct SceneThumbQuery {
    /// When `low`, prefer `{stem}.lq.jpg` (data-saver, R09). Falls back to original.
    quality: Option<String>,
}

#[derive(Deserialize)]
struct UrlSubtitleQuery {
    url: String,
    lang: Option<String>,
}

#[derive(Deserialize)]
struct CookieBody {
    cookies: String,
}

#[derive(Deserialize)]
struct MergeDuplicatesBody {
    keep_id: String,
    remove_ids: Vec<String>,
    delete_files: Option<bool>,
}

mod files;
mod lan_auth;
mod rate_limit;
mod streaming;

pub use lan_auth::{build_lan_auth_snapshot, read_scope_allowed, LanAuthSnapshot};

use files::{list_files, stream_file};
use streaming::serve_file_with_range;

use crate::models::{BatchUpdateScenesRequest, UpdateSceneRequest};
use serde::Deserialize;

pub struct LanServer {
    shutdown: Option<oneshot::Sender<()>>,
    _mdns: Option<ServiceDaemon>,
    /// Snapshot of auth config used at start (for restart decisions).
    pub lan_auth_enabled: bool,
    pub token_empty: bool,
    /// Fingerprint of active scoped + primary tokens (restart when it changes).
    pub auth_fingerprint: String,
    /// True for the unauthenticated-surface-locked on-device (127.0.0.1) server.
    pub loopback: bool,
    /// The token this server instance requires for `/api` routes. Loopback
    /// servers always have a non-empty one: on a phone every other app can
    /// reach 127.0.0.1.
    pub token: String,
}

impl LanServer {
    pub async fn start(
        app: Arc<AppState>,
        port: u16,
        token: String,
        lan_auth_enabled: bool,
        static_dir: Option<PathBuf>,
    ) -> AppResult<Self> {
        LanServer::start_inner(app, port, token, lan_auth_enabled, static_dir, false).await
    }

    pub async fn start_loopback(
        app: Arc<AppState>,
        port: u16,
        token: String,
        static_dir: Option<PathBuf>,
    ) -> AppResult<Self> {
        // Loopback servers always authenticate. The on-device surface is still
        // limited further by loopback_route_allowed (read-only media only), but
        // even those media routes require the token: other on-device apps can
        // open arbitrary sockets to 127.0.0.1.
        LanServer::start_inner(app, port, token, true, static_dir, true).await
    }

    async fn start_inner(
        app: Arc<AppState>,
        port: u16,
        token: String,
        lan_auth_enabled: bool,
        static_dir: Option<PathBuf>,
        loopback: bool,
    ) -> AppResult<Self> {
        let settings = app.get_settings().unwrap_or_default();
        let auth_snapshot = build_lan_auth_snapshot(&settings);
        let auth_fingerprint = auth_snapshot.fingerprint();
        let api = ApiState {
            app,
            token: token.clone(),
            auth_snapshot,
            lan_auth_enabled,
            loopback,
            queue_limiter: Arc::new(rate_limit::QueueRateLimiter::new()),
        };
        let api_router = Router::new()
            .route("/api/health", get(health))
            .route("/api/network/state", post(network_state))
            .route("/api/network/info", get(network_info))
            .route("/api/sites", get(list_sites))
            .route("/api/sites/{id}/browse", get(browse))
            .route("/api/sites/{id}/categories", get(site_categories))
            .route("/api/downloads", get(list_downloads).post(queue_download))
            .route("/api/downloads/bulk", post(queue_bulk_import))
            .route("/api/downloads/reorder", post(reorder_downloads_lan))
            .route(
                "/api/downloads/{id}/start-after",
                post(set_download_start_after_lan),
            )
            .route("/api/downloads/{id}/cancel", post(cancel_download))
            .route("/api/downloads/{id}/pause", post(pause_download))
            .route("/api/downloads/{id}/resume", post(resume_download))
            .route("/api/downloads/{id}/retry", post(retry_download))
            .route(
                "/api/downloads/{id}",
                axum::routing::delete(delete_download),
            )
            .route("/api/scenes", get(list_scenes))
            .route(
                "/api/scenes/{id}",
                get(get_scene).patch(update_scene).delete(delete_scene),
            )
            .route("/api/scenes/{id}/restore", post(restore_scene_lan))
            .route("/api/scenes/{id}/thumb", get(scene_thumb))
            .route("/api/scenes/{id}/storyboard", get(scene_storyboard))
            .route("/api/scenes/{id}/subtitles", get(list_scene_subtitles))
            .route("/api/scenes/{id}/subtitles/{track}", get(scene_subtitle))
            .route("/api/scenes/{id}/media", get(scene_media))
            .route("/api/scenes/batch", post(batch_update_scenes))
            .route("/api/scenes/transcode", post(transcode_scenes))
            .route("/api/media/resolve", post(resolve_media_details))
            .route("/api/media/comments", get(resolve_media_comments))
            .route("/api/media/stream-url", post(resolve_stream_url))
            .route("/api/media/subtitles", get(list_url_subtitles))
            .route("/api/media/subtitles/vtt", get(url_subtitle_vtt))
            .route("/api/media/livestream", post(resolve_livestream))
            .route("/api/media/record-livestream", post(record_livestream))
            .route("/api/media/proxy", get(proxy_remote_media))
            .route("/api/performers/ensure", post(ensure_performer))
            .route("/api/files", get(list_files))
            .route("/api/files/stream", get(stream_file))
            .route("/api/sites/pornhub/categories", get(pornhub_categories))
            .route("/api/performers", get(list_performers))
            .route("/api/performers/merge", post(merge_performers))
            .route("/api/performers/{id}/image", put(set_performer_image))
            .route("/api/performers/{id}/aliases", put(set_performer_aliases))
            .route(
                "/api/performers/{id}/attributes",
                put(set_performer_attributes),
            )
            .route("/api/tags", get(list_tags))
            .route("/api/tags/{id}/parent", put(set_tag_parent))
            .route("/api/library/metadata-export", get(export_library_metadata))
            .route("/api/duplicates", get(list_duplicates))
            .route("/api/duplicates/merge", post(merge_duplicates))
            .route("/api/cookies", get(list_cookies))
            .route(
                "/api/cookies/{id}",
                post(save_cookies).delete(delete_cookies),
            )
            .route("/api/settings", get(get_settings).put(put_settings))
            .route(
                "/api/settings/backup",
                get(export_settings_backup).post(import_settings_backup),
            )
            .route(
                "/api/settings/backup/export",
                post(export_settings_backup_with_cookies),
            )
            .route("/api/library/scan", post(scan_library))
            .route("/api/library/watch-folder", get(watch_folder_status))
            .route(
                "/api/library/scheduled-backup",
                get(scheduled_backup_status),
            )
            .route(
                "/api/library/thumbs",
                post(generate_missing_thumbs).delete(clear_all_thumbs),
            )
            .route("/api/library/rehash", post(rehash_scene_hashes))
            .route("/api/system/versions", get(binary_versions))
            .route("/api/diagnostics", get(diagnostics))
            .route("/api/logs", get(list_logs))
            .route("/api/logs/clear", post(clear_logs_route))
            .route(
                "/api/library/orphans",
                get(list_orphan_sidecars).delete(delete_orphan_sidecar),
            )
            .route("/api/library/thumb-cache", get(thumb_cache_stats))
            .route("/api/library/storage-stats", get(library_storage_stats))
            .route("/api/library/apply-naming", post(apply_naming_template))
            .route("/api/library/filter", post(list_scenes_with_filter))
            .route("/api/library/ffmpeg-status", get(ffmpeg_status))
            .route("/api/scenes/{id}/probe", post(probe_scene_metadata))
            .route("/api/scenes/{id}/thumb", delete(clear_scene_thumb))
            .route(
                "/api/scenes/{id}/thumb/frame",
                post(set_scene_thumb_from_frame),
            )
            .route("/api/scenes/{id}/thumb/url", post(set_scene_thumb_from_url))
            .route(
                "/api/scenes/{id}/thumb/upload",
                post(set_scene_thumb_from_image),
            )
            .route(
                "/api/scenes/{id}/watch",
                post(record_watch_progress).get(get_watch_progress),
            )
            .route("/api/scenes/watch", post(mark_watched))
            .route("/api/watch-progress", get(list_watch_progress))
            .route("/api/library/watched-urls", get(list_watched_urls))
            .route(
                "/api/saved-searches",
                get(list_saved_searches).post(save_search),
            )
            .route(
                "/api/saved-searches/{id}",
                delete(delete_saved_search).patch(update_saved_search),
            )
            .route("/api/saved-searches/{id}/check", post(check_saved_search))
            .route(
                "/api/saved-searches/{id}/dismiss",
                post(dismiss_saved_search_news),
            )
            .route("/api/watchlist/poll", post(poll_watchlist))
            .route("/api/watchlist/status", get(watchlist_status))
            .route(
                "/api/library/probe-durations",
                post(probe_library_durations),
            )
            .route("/api/studios", get(list_studios_lan))
            .route("/api/studios/{id}/scenes", get(list_studio_scenes_lan))
            .route("/api/scenes/{id}/suggest-tags", get(suggest_scene_tags_lan))
            .route(
                "/api/collections",
                get(list_collections_lan).post(create_collection_lan),
            )
            .route(
                "/api/collections/{id}",
                delete(delete_collection_lan).patch(update_collection_lan),
            )
            .route(
                "/api/collections/{id}/scenes",
                get(list_collection_scenes_lan),
            )
            .route(
                "/api/collections/{id}/scenes/reorder",
                post(reorder_collection_scenes_lan),
            )
            .route("/api/collections/{id}/export", get(export_collection_lan))
            .route(
                "/api/collections/{id}/scenes/{scene_id}",
                post(add_scene_to_collection_lan).delete(remove_scene_from_collection_lan),
            )
            .route(
                "/api/scenes/{id}/collections",
                get(scene_collection_ids_lan),
            )
            .route(
                "/api/stashbox/endpoints",
                get(list_stashbox_lan).post(save_stashbox_lan),
            )
            .route("/api/stashbox/endpoints/{id}", delete(delete_stashbox_lan))
            .route("/api/stashbox/endpoints/{id}/test", post(test_stashbox_lan))
            .route("/api/stashbox/query", post(query_stashdb_lan))
            .route("/api/stashbox/unenriched", get(list_unenriched_lan))
            .route(
                "/api/stashbox/search-scenes",
                post(search_stashdb_scenes_lan),
            )
            .route(
                "/api/stashbox/search-performers",
                post(search_stashdb_performers_lan),
            )
            .route("/api/stashbox/apply", post(apply_stashdb_lan))
            .route("/api/stashbox/submit", post(submit_stashdb_lan))
            .route("/api/stashbox/link-performer", post(link_performer_lan))
            .layer(middleware::from_fn_with_state(
                api.clone(),
                lan_guard_middleware,
            ))
            .layer(middleware::from_fn_with_state(api.clone(), auth_middleware))
            .with_state(api);

        let router = if let Some(dir) = static_dir.filter(|d| d.join("index.html").exists()) {
            let index = dir.join("index.html");
            Router::new()
                .merge(api_router)
                .fallback_service(ServeDir::new(dir).not_found_service(ServeFile::new(index)))
        } else {
            api_router
        };

        let router = router.layer(CorsLayer::permissive());

        let addr = if loopback {
            SocketAddr::from(([127, 0, 0, 1], port))
        } else {
            SocketAddr::from(([0, 0, 0, 0], port))
        };
        let listener = tokio::net::TcpListener::bind(addr).await?;
        let (tx, rx) = oneshot::channel::<()>();

        tokio::spawn(async move {
            axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await
            .ok();
        });

        let mdns = if loopback {
            None
        } else {
            advertise_mdns(port).ok()
        };

        Ok(Self {
            shutdown: Some(tx),
            _mdns: mdns,
            lan_auth_enabled,
            token_empty: token.is_empty(),
            auth_fingerprint,
            loopback,
            token,
        })
    }

    /// Bearer token `/api` routes require (may be empty for tokenless desktop
    /// servers when LAN auth is disabled).
    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn is_loopback(&self) -> bool {
        self.loopback
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

fn advertise_mdns(port: u16) -> AppResult<ServiceDaemon> {
    let mdns = ServiceDaemon::new().map_err(|e| AppError::Other(e.to_string()))?;
    let ip = crate::discovery::local_ipv4_for_mdns();
    let ip_str = ip.to_string();
    let host_name = format!("{ip_str}.local.");
    let properties = [("version", env!("CARGO_PKG_VERSION"))];
    let info = ServiceInfo::new(
        crate::discovery::SERVICE_TYPE,
        "ArcHive",
        &host_name,
        &ip_str,
        port,
        &properties[..],
    )
    .map_err(|e| AppError::Other(e.to_string()))?;
    mdns.register(info)
        .map_err(|e| AppError::Other(e.to_string()))?;
    Ok(mdns)
}

async fn auth_middleware(
    State(state): State<ApiState>,
    mut req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    if req.uri().path() == "/api/health" || !req.uri().path().starts_with("/api/") {
        return next.run(req).await;
    }
    // The on-device (loopback) server runs without a bearer token, and on a
    // phone every other app can reach 127.0.0.1. It must therefore only expose
    // the read-only media routes the WebView needs; settings, cookies,
    // downloads and scene mutations stay on the authenticated LAN server (the
    // mobile UI calls those over IPC).
    if state.loopback && !loopback_route_allowed(req.method(), req.uri().path()) {
        return (
            StatusCode::NOT_FOUND,
            "not available on the on-device server",
        )
            .into_response();
    }
    if !state.lan_auth_enabled || (state.token.is_empty() && state.auth_snapshot.entries.is_empty())
    {
        req.extensions_mut().insert(LanCaller {
            label: "anonymous".into(),
            scope: "admin".into(),
        });
        return next.run(req).await;
    }
    let header_token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let query_token = req.uri().query().and_then(|q| {
        url::form_urlencoded::parse(q.as_bytes())
            .find(|(k, _)| k == "token")
            .map(|(_, v)| v.into_owned())
            .filter(|s| !s.is_empty())
    });
    let provided = header_token.or(query_token).unwrap_or_default();
    if provided.is_empty() {
        return (StatusCode::UNAUTHORIZED, "invalid token").into_response();
    }

    // Loopback: only the primary host token (on-device surface stays narrow).
    let (scope, label) = if state.loopback {
        if provided == state.token {
            (crate::models::LanTokenScope::Admin, "host".to_string())
        } else {
            return (StatusCode::UNAUTHORIZED, "invalid token").into_response();
        }
    } else {
        match state.auth_snapshot.resolve_entry(&provided) {
            Some(entry) => (entry.scope.clone(), entry.label.clone()),
            None => return (StatusCode::UNAUTHORIZED, "invalid token").into_response(),
        }
    };

    if matches!(scope, crate::models::LanTokenScope::Read)
        && !read_scope_allowed(req.method(), req.uri().path())
    {
        return (StatusCode::FORBIDDEN, "insufficient scope (read token)").into_response();
    }

    let scope_name = match scope {
        crate::models::LanTokenScope::Read => "read",
        crate::models::LanTokenScope::Admin => "admin",
    };
    req.extensions_mut().insert(LanCaller {
        label,
        scope: scope_name.into(),
    });
    // Store the authenticated token in request extensions so handlers can use it
    // (e.g. to embed the caller's token in proxy URLs instead of the primary token).
    req.extensions_mut().insert(provided);
    next.run(req).await
}

async fn lan_guard_middleware(
    State(state): State<ApiState>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    if !path.starts_with("/api/") || path == "/api/health" {
        return next.run(req).await;
    }

    let caller = req
        .extensions()
        .get::<LanCaller>()
        .cloned()
        .unwrap_or(LanCaller {
            label: "anonymous".into(),
            scope: "unknown".into(),
        });
    let ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_string())
        .unwrap_or_else(|| "unknown".into());

    if rate_limit::is_queue_mutation(&method, &path) {
        let key = rate_limit::limiter_key(&caller.label, &ip);
        if let Err(wait) = state
            .queue_limiter
            .try_take(&key, std::time::Instant::now())
        {
            crate::log_buffer::LogBuffer::instance().push(
                "WARN",
                "lan-audit",
                format!(
                    "{method} {path} label={} scope={} ip={ip} status=429",
                    caller.label, caller.scope
                ),
            );
            let mut response =
                (StatusCode::TOO_MANY_REQUESTS, "queue rate limit exceeded").into_response();
            if let Ok(value) = HeaderValue::from_str(&wait.as_secs().max(1).to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            return response;
        }
    }

    let mutating = rate_limit::is_mutating(&method);
    let response = next.run(req).await;
    if mutating {
        crate::log_buffer::LogBuffer::instance().push(
            "INFO",
            "lan-audit",
            format!(
                "{method} {path} label={} scope={} ip={ip} status={}",
                caller.label,
                caller.scope,
                response.status().as_u16()
            ),
        );
    }
    response
}

/// Routes the unauthenticated on-device server may serve: the media the WebView
/// loads directly (scene media/thumb, file streaming, the HLS/CDN proxy) plus
/// the health probe. Everything else is a mutation or exposes app data, and is
/// reachable over IPC instead.
fn loopback_route_allowed(method: &Method, path: &str) -> bool {
    if !matches!(*method, Method::GET | Method::HEAD) {
        return false;
    }
    if path == "/api/health"
        || path == "/api/files/stream"
        || path == "/api/media/proxy"
        || path == "/api/media/subtitles"
        || path == "/api/media/subtitles/vtt"
    {
        return true;
    }
    path.starts_with("/api/scenes/")
        && (path.ends_with("/media")
            || path.ends_with("/thumb")
            || path.ends_with("/storyboard")
            || path.contains("/subtitles"))
}

async fn health(State(state): State<ApiState>) -> Json<serde_json::Value> {
    let h = AppState::health();
    let settings = state.app.get_settings().ok();
    let library_path = settings.as_ref().map(|s| s.library_path.clone());
    let port = settings.as_ref().map(|s| s.lan_port).unwrap_or(8787);
    // Prefer ARCHHIVE_PUBLIC_URL in Docker (bridge IPs like 172.x are unreachable
    // from the host browser). Loopback never advertises a LAN address.
    let lan_url = public_lan_url(state.loopback, port);
    Json(serde_json::json!({
        "status": h.status,
        "version": h.version,
        "lan": !state.loopback,
        "loopback": state.loopback,
        "auth_required": state.lan_auth_enabled
            && (!state.token.is_empty() || !state.auth_snapshot.entries.is_empty()),
        "scopes_supported": ["read", "admin"],
        "library_path": library_path,
        "lan_url": lan_url,
    }))
}

/// Advertised base URL for QR / Remote LAN clients.
fn public_lan_url(loopback: bool, port: u16) -> String {
    if let Ok(public) = std::env::var("ARCHHIVE_PUBLIC_URL") {
        let trimmed = public.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if loopback {
        format!("http://127.0.0.1:{port}")
    } else {
        format!("http://{}:{port}", crate::discovery::local_ipv4_for_mdns())
    }
}

async fn list_sites(State(state): State<ApiState>) -> Json<serde_json::Value> {
    let sites = state.app.list_sites().await;
    Json(serde_json::json!(sites))
}

async fn browse(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(params): Query<BrowseParams>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let kind = parse_kind(&params.kind).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let orientation = params
        .orientation
        .as_deref()
        .map(parse_orientation)
        .transpose()
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let page = state
        .app
        .browse(
            &id,
            kind,
            &params.slug,
            params.page.unwrap_or(1),
            orientation,
            crate::models::BrowseFilters {
                sort: params.sort,
                period: params.period,
                duration: params.duration,
                quality: params.quality,
                include: params.include,
                exclude: params.exclude,
                tag: params.tag,
                country: params.country,
            },
        )
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!(page)))
}

async fn site_categories(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let cats = state
        .app
        .list_site_categories(&id, params.get("group").map(String::as_str))
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!(cats)))
}

async fn list_downloads(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let jobs = state
        .app
        .list_downloads()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(jobs)))
}

async fn reorder_downloads_lan(
    State(state): State<ApiState>,
    Json(body): Json<serde_json::Value>,
) -> Result<StatusCode, StatusCode> {
    let job_ids: Vec<String> = body
        .get("job_ids")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .ok_or(StatusCode::BAD_REQUEST)?;
    state.app.reorder_downloads(&job_ids).map_err(|e| match e {
        crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct StartAfterBody {
    start_after: Option<String>,
}

async fn set_download_start_after_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<StartAfterBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let job = state
        .app
        .set_download_start_after(&id, body.start_after)
        .map_err(|e| match e {
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(serde_json::json!(job)))
}

async fn queue_download(
    State(state): State<ApiState>,
    Json(body): Json<QueueBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let job = state
        .app
        .queue_download(&body.url, body.adapter.as_deref(), body.title.as_deref())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(job)))
}

#[derive(Deserialize)]
struct BulkImportBody {
    urls: Vec<String>,
    expand_browse: Option<bool>,
    import_all: Option<bool>,
}

async fn queue_bulk_import(
    State(state): State<ApiState>,
    Json(body): Json<BulkImportBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Remote LAN clients must not import host filesystem paths.
    let urls: Vec<String> = body
        .urls
        .into_iter()
        .filter(|url| !crate::downloads::bulk::is_local_media_url(url))
        .collect();
    let result = state
        .app
        .queue_bulk_import(
            &urls,
            body.expand_browse.unwrap_or(true),
            body.import_all.unwrap_or(false),
        )
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn pause_download(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .pause_download(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn resume_download(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .resume_download(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn retry_download(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .retry_download(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_download(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .delete_download(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel_download(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .cancel_download(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_scenes(
    State(state): State<ApiState>,
    Query(q): Query<ScenesQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let (limit, offset) = scenes_limit_offset(&q);
    // Filter aliases (tag/performer/min_duration/…) route through SceneFilter.
    // Plain `q` FTS search stays on list_scenes — combining both is out of scope.
    if scenes_query_wants_filter(&q) {
        let filter = scene_filter_from_query(&q);
        let scenes = state
            .app
            .list_scenes_with_filter(&filter, limit, offset)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        return Ok(Json(serde_json::json!(scenes)));
    }
    let sort = match q.sort.as_deref() {
        Some("name") => crate::models::SceneSort::Name,
        // Q2: `downloaded` is an alias of `newest` (created_at DESC — there is
        // no separate downloaded_at column). Accept it explicitly so mobile
        // clients don't silently get a different order than they asked for.
        Some("downloaded") => crate::models::SceneSort::Downloaded,
        _ => crate::models::SceneSort::Newest,
    };
    let scenes = state
        .app
        .list_scenes(q.q.as_deref(), sort, limit, offset)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(scenes)))
}

async fn delete_scene(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(q): Query<DeleteSceneQuery>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .delete_scene(&id, q.delete_files.unwrap_or(false))
        .map_err(|e| match e {
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn restore_scene_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state.app.restore_scene(&id).map_err(|e| match e {
        crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Vault content is only served when the session is unlocked *and* either the
/// request came from the on-device loopback server or the user opted into LAN
/// exposure. A bearer token is not a biometric check, so the LAN default is
/// "invisible".
fn vault_media_allowed(state: &ApiState) -> Result<(), StatusCode> {
    let settings = state
        .app
        .get_settings()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !state.loopback && !settings.vault_lan_exposed {
        return Err(StatusCode::FORBIDDEN);
    }
    if settings.vault_enabled && state.app.media_vault.is_unlocked() {
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}

/// Refuse access to a scene whose file lives in the vault unless the vault
/// gate is open. Reported as 404 so a locked vault does not confirm that a
/// given scene exists.
fn guard_vault_path(state: &ApiState, path: Option<&str>) -> Result<(), StatusCode> {
    match path {
        Some(p) if state.app.media_vault.is_vault_path(p) => match vault_media_allowed(state) {
            Ok(()) => Ok(()),
            Err(_) => Err(StatusCode::NOT_FOUND),
        },
        _ => Ok(()),
    }
}

async fn get_scene(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scene = state
        .app
        .get_scene(&id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    guard_vault_path(&state, scene.path.as_deref())?;
    guard_vault_path(&state, scene.thumb.as_deref())?;
    Ok(Json(serde_json::json!(scene)))
}

async fn update_scene(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateSceneRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scene = state
        .app
        .update_scene(
            &id,
            body.title.as_deref(),
            body.performers.as_deref(),
            body.tags.as_deref(),
            body.rename_file.unwrap_or(false),
            body.notes.as_deref(),
            body.rating,
            body.studio_name.as_deref(),
            body.content_rating,
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(scene)))
}

async fn scene_thumb(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(q): Query<SceneThumbQuery>,
) -> Result<Response, StatusCode> {
    let scene = state
        .app
        .get_scene(&id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    // Never fall back to the video path - that reads entire movies as fake JPEGs.
    let thumb_path = scene.thumb.ok_or(StatusCode::NOT_FOUND)?;
    guard_vault_path(&state, Some(&thumb_path))?;
    let lower = thumb_path.to_lowercase();
    if !(lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif"))
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let want_low = q
        .quality
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("low"));
    let path =
        crate::library::thumbnail::pick_thumb_path(std::path::PathBuf::from(&thumb_path), want_low);
    if !path.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    let serve_lower = path.to_string_lossy().to_lowercase();
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let content_type = if serve_lower.ends_with(".png") {
        "image/png"
    } else if serve_lower.ends_with(".webp") {
        "image/webp"
    } else if serve_lower.ends_with(".gif") {
        "image/gif"
    } else {
        "image/jpeg"
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(bytes))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// Serve `{stem}.storyboard.jpg` contact sheet for SceneCard hover scrub (R15).
async fn scene_storyboard(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Response, StatusCode> {
    let scene = state
        .app
        .get_scene(&id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let path = if let Some(ref video) = scene.path {
        crate::library::thumbnail::storyboard_path_for_video(std::path::Path::new(video))
    } else if let Some(ref thumb) = scene.thumb {
        crate::library::thumbnail::storyboard_path_from_thumb(std::path::Path::new(thumb))
    } else {
        return Err(StatusCode::NOT_FOUND);
    };
    let path_str = path.to_string_lossy().to_string();
    guard_vault_path(&state, Some(&path_str))?;
    if !path.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    let canonical = path.canonicalize().map_err(|_| StatusCode::NOT_FOUND)?;
    // Mirror scene_media: vault paths get the vault gate; everything else must
    // live under the library root (rejects symlink escapes).
    if state
        .app
        .media_vault
        .is_vault_path(&canonical.to_string_lossy())
    {
        guard_vault_path(&state, Some(&canonical.to_string_lossy()))?;
    } else {
        let library_root = state
            .app
            .cached_library_root()
            .map_err(|_| StatusCode::FORBIDDEN)?;
        if !canonical.starts_with(&library_root) {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let bytes = tokio::fs::read(&canonical)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/jpeg")
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .body(Body::from(bytes))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn list_scene_subtitles(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scene = state
        .app
        .get_scene(&id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    guard_vault_path(&state, scene.path.as_deref())?;
    let tracks = state
        .app
        .list_scene_subtitles(&id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(Json(serde_json::json!(tracks)))
}

async fn scene_subtitle(
    State(state): State<ApiState>,
    Path((id, track)): Path<(String, String)>,
) -> Result<Response, StatusCode> {
    let scene = state
        .app
        .get_scene(&id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let video = scene.path.as_deref().ok_or(StatusCode::NOT_FOUND)?;
    guard_vault_path(&state, Some(video))?;
    if !crate::library::subtitles::is_safe_track_id(&track) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let sidecar =
        crate::library::subtitles::sidecar_path_for_track(std::path::Path::new(video), &track)
            .ok_or(StatusCode::NOT_FOUND)?;
    let sidecar_str = sidecar.to_string_lossy().to_string();
    guard_vault_path(&state, Some(&sidecar_str))?;
    let canonical = sidecar.canonicalize().map_err(|_| StatusCode::NOT_FOUND)?;
    if state
        .app
        .media_vault
        .is_vault_path(&canonical.to_string_lossy())
    {
        guard_vault_path(&state, Some(&canonical.to_string_lossy()))?;
    } else {
        let library_root = state
            .app
            .cached_library_root()
            .map_err(|_| StatusCode::FORBIDDEN)?;
        if !canonical.starts_with(&library_root) {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let vtt =
        crate::library::subtitles::read_track_vtt(&canonical).map_err(|_| StatusCode::NOT_FOUND)?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/vtt; charset=utf-8")
        .header(header::CACHE_CONTROL, "private, max-age=60")
        .body(Body::from(vtt))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn list_url_subtitles(
    State(state): State<ApiState>,
    Query(q): Query<UrlSubtitleQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let tracks = state
        .app
        .list_url_subtitles(&q.url)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(tracks)))
}

async fn url_subtitle_vtt(
    State(state): State<ApiState>,
    Query(q): Query<UrlSubtitleQuery>,
) -> Result<Response, StatusCode> {
    let lang = q.lang.as_deref().unwrap_or("").trim();
    if lang.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let vtt = state
        .app
        .read_url_subtitle_vtt(&q.url, lang)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/vtt; charset=utf-8")
        .body(Body::from(vtt))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(Deserialize)]
struct SceneMediaQuery {
    quality: Option<String>,
}

async fn scene_media(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(query): Query<SceneMediaQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Response, StatusCode> {
    let scene = state
        .app
        .get_scene(&id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let media_path = scene.path.ok_or(StatusCode::NOT_FOUND)?;
    let path = std::path::Path::new(&media_path);
    if !path.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    let library_root = state
        .app
        .cached_library_root()
        .map_err(|_| StatusCode::FORBIDDEN)?;
    let canonical_file = path.canonicalize().map_err(|_| StatusCode::NOT_FOUND)?;
    // Vaulted media lives outside the library root, so it needs its own
    // containment check plus the vault gate.
    if state
        .app
        .media_vault
        .is_vault_path(&canonical_file.to_string_lossy())
    {
        guard_vault_path(&state, Some(&media_path))?;
    } else if !canonical_file.starts_with(&library_root) {
        return Err(StatusCode::FORBIDDEN);
    }
    let serve_path = if query
        .quality
        .as_deref()
        .is_some_and(|q| q.eq_ignore_ascii_case("low"))
    {
        match state.app.ensure_low_rendition(&id, &canonical_file) {
            Ok(Some(low)) => low.canonicalize().unwrap_or(low),
            Ok(None) => {
                let mut response =
                    (StatusCode::SERVICE_UNAVAILABLE, "low rendition encoding").into_response();
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
                return Ok(response);
            }
            Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
        }
    } else {
        canonical_file.clone()
    };
    let mut response = serve_file_with_range(&serve_path, &headers).await?;
    if streaming::is_video_path(&serve_path) {
        if let Ok(cd) = HeaderValue::from_str("inline") {
            response
                .headers_mut()
                .insert(header::CONTENT_DISPOSITION, cd);
        }
    }
    Ok(response)
}

async fn batch_update_scenes(
    State(state): State<ApiState>,
    Json(body): Json<BatchUpdateScenesRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .batch_update_scenes(
            &body.scene_ids,
            body.performers_add.as_deref(),
            body.tags_add.as_deref(),
            body.performers_remove.as_deref(),
            body.tags_remove.as_deref(),
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn pornhub_categories(
    State(state): State<ApiState>,
    Query(q): Query<CategoriesQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let orientation = q
        .orientation
        .as_deref()
        .map(parse_orientation)
        .transpose()
        .map_err(|_| StatusCode::BAD_REQUEST)?
        .unwrap_or(crate::models::BrowseOrientation::Straight);
    let categories = state
        .app
        .list_pornhub_categories(orientation)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(categories)))
}

async fn list_performers(
    State(state): State<ApiState>,
    Query(q): Query<ScenesQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let performers = state
        .app
        .list_performers(
            q.q.as_deref(),
            q.cup_size.as_deref(),
            q.hair_color.as_deref(),
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(performers)))
}

async fn list_tags(State(state): State<ApiState>) -> Result<Json<serde_json::Value>, StatusCode> {
    let tags = state
        .app
        .list_tags()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(tags)))
}

async fn list_duplicates(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let groups = state
        .app
        .find_duplicates()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(groups)))
}

async fn merge_duplicates(
    State(state): State<ApiState>,
    Json(body): Json<MergeDuplicatesBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .merge_duplicates(
            &body.keep_id,
            &body.remove_ids,
            body.delete_files.unwrap_or(false),
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn list_cookies(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let sites = state
        .app
        .list_cookie_sites()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(sites)))
}

async fn save_cookies(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<CookieBody>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .save_site_cookies(&id, &body.cookies)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_cookies(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .delete_site_cookies(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_settings(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let settings = state
        .app
        .get_settings_public()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(settings)))
}

async fn put_settings(
    State(state): State<ApiState>,
    Json(body): Json<crate::models::AppSettings>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .save_settings(&body)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn export_settings_backup(
    State(state): State<ApiState>,
) -> Result<Json<crate::models::SettingsBackup>, StatusCode> {
    let backup = state
        .app
        .export_settings_backup()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(backup))
}

#[derive(Deserialize)]
struct ExportBackupPasswordBody {
    password: String,
}

async fn export_settings_backup_with_cookies(
    State(state): State<ApiState>,
    Json(body): Json<ExportBackupPasswordBody>,
) -> Result<Json<crate::models::SettingsBackup>, StatusCode> {
    let backup = state
        .app
        .export_settings_backup_with_cookies(&body.password)
        .map_err(|e| match e {
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(backup))
}

#[derive(Deserialize)]
struct ImportBackupBody {
    backup: crate::models::SettingsBackup,
    #[serde(default)]
    options: Option<crate::models::SettingsBackupImportOptions>,
}

async fn import_settings_backup(
    State(state): State<ApiState>,
    Json(body): Json<ImportBackupBody>,
) -> Result<Json<crate::models::SettingsBackupImportResult>, StatusCode> {
    let opts = body
        .options
        .unwrap_or(crate::models::SettingsBackupImportOptions {
            include_remote_credentials: false,
            password: None,
        });
    let result = state
        .app
        .import_settings_backup(&body.backup, &opts)
        .map_err(|e| match e {
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(result))
}

async fn scan_library(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let app = state.app.clone();
    let result = tokio::task::spawn_blocking(move || app.scan_library())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let _ = state.app.generate_missing_thumbs().await;
    Ok(Json(serde_json::json!(result)))
}

async fn watch_folder_status(
    State(state): State<ApiState>,
) -> Result<Json<crate::models::WatchFolderStatus>, StatusCode> {
    Ok(Json(state.app.watch_folder_status()))
}

async fn scheduled_backup_status(
    State(state): State<ApiState>,
) -> Result<Json<crate::models::ScheduledBackupStatus>, StatusCode> {
    Ok(Json(state.app.scheduled_backup_status()))
}

async fn generate_missing_thumbs(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .generate_missing_thumbs()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn rehash_scene_hashes(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .rehash_scene_hashes()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

#[derive(Deserialize)]
struct ResolveBody {
    url: String,
}

async fn resolve_media_details(
    State(state): State<ApiState>,
    Json(body): Json<ResolveBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let item = state
        .app
        .resolve_media_details(&body.url)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!(item)))
}

#[derive(Deserialize)]
struct MediaCommentsQuery {
    url: String,
}

/// Read-only comments (R49). GET so read-scoped LAN tokens may call it;
/// the handler performs no writes.
async fn resolve_media_comments(
    State(state): State<ApiState>,
    Query(q): Query<MediaCommentsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let result = state
        .app
        .resolve_media_comments(&q.url)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!(result)))
}

async fn resolve_stream_url(
    State(state): State<ApiState>,
    Json(body): Json<ResolveBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let stream_url = state
        .app
        .resolve_stream_url(&body.url)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "stream_url": stream_url })))
}

async fn resolve_livestream(
    State(state): State<ApiState>,
    // Auth middleware inserts the caller's token as a `String` extension;
    // `Option<Extension<_>>` because unauthenticated loopback requests have
    // none. (A full `Request` extractor here would consume the body before
    // `Json` and break the axum Handler bound.)
    caller: Option<Extension<String>>,
    Json(body): Json<ResolveBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let proxy_referer = crate::sites::urls::livestream_proxy_referer(&body.url);
    let embed_url = crate::sites::urls::derive_embed_url(&body.url);
    // Resolve via the native/yt-dlp cascade. If it fails, fall back to the
    // embed iframe (e.g. Chaturbate affiliate embed with embed_video_only=1).
    // The failure reason is surfaced as `stream_error` so the UI can show why
    // direct HLS was unavailable (cookies, separate A/V, expired session…).
    // `audio_url` carries a separate audio chunklist for cams that serve split
    // audio/video streams; the player syncs it with the video element.
    //
    // On success the URLs are proxy-wrapped: cam CDNs are Referer/cookie and
    // (mmcdn) TLS-fingerprint gated, so a bare WebView fetch 403s. The proxy
    // replays with the room Referer + vault cookie and rewrites playlists.
    // Aggregator listing URLs detect as camsfinder/camgirlfinder, so wrap by
    // the resolved CDN host and use the underlying room as Referer.
    // Embed the caller's token (set by auth_middleware) in proxy URLs
    // instead of the primary token.
    let caller_token = caller.as_ref().map(|Extension(t)| t.as_str());
    let wrap = |u: &str| -> String {
        if crate::sites::urls::livestream_needs_proxy(&body.url, u) {
            state
                .app
                .proxied_livestream_url(u, &proxy_referer, caller_token)
        } else {
            u.to_string()
        }
    };
    let (stream_url, audio_url, stream_error) =
        match state.app.resolve_livestream_urls(&body.url).await {
            Ok((v, a)) => (wrap(&v), a.as_deref().map(wrap), String::new()),
            Err(e) => {
                tracing::warn!(
                    "resolve_stream_url failed for live stream, falling back to embed iframe: {}",
                    e
                );
                (
                    String::new(),
                    None,
                    e.to_string().replace("site error:", "").trim().to_string(),
                )
            }
        };
    Ok(Json(serde_json::json!({
        "stream_url": stream_url,
        "audio_url": audio_url,
        "embed_url": embed_url,
        "stream_error": stream_error,
    })))
}

#[derive(Deserialize)]
struct RecordLivestreamBody {
    url: String,
    #[serde(default)]
    duration_secs: Option<u32>,
}

async fn record_livestream(
    State(state): State<ApiState>,
    Json(body): Json<RecordLivestreamBody>,
) -> Result<Json<crate::models::DownloadJob>, StatusCode> {
    state
        .app
        .record_livestream(&body.url, body.duration_secs)
        .await
        .map(Json)
        .map_err(|e| {
            tracing::warn!("record_livestream failed: {e}");
            StatusCode::BAD_REQUEST
        })
}

/// Byte stream returned by the media proxy for non-HLS bodies.
type ProxiedStream = std::pin::Pin<
    Box<dyn futures_util::Stream<Item = Result<axum::body::Bytes, std::io::Error>> + Send>,
>;

/// Rendition identity of an mmcdn playlist URL: `chunklist_<index>_<kind>`.
///
/// mmcdn child playlists are named `chunklist_<index>_<kind>_<id>_llhls.m3u8`;
/// the `<id>` part is stable per stream, so matching on the first three
/// components maps an expired-session request onto the same rendition in a
/// freshly resolved master manifest.
fn playlist_rendition_key(url: &str) -> Option<String> {
    let path = url::Url::parse(url).ok()?.path().to_string();
    let name = path.rsplit('/').next()?;
    let mut parts = name.split('_');
    let kind_word = parts.next()?;
    let index = parts.next()?;
    let media = parts.next()?;
    if kind_word != "chunklist" || index.is_empty() || media.is_empty() {
        return None;
    }
    Some(format!("{kind_word}_{index}_{media}"))
}

/// Collect the child playlist URIs referenced by an HLS manifest.
///
/// Covers both bare URI lines (variant playlists) and `URI="..."` attributes
/// (alternate renditions / audio groups).
fn playlist_child_uris(manifest: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(start) = trimmed.find("URI=\"") {
            let rest = &trimmed[start + 5..];
            if let Some(end) = rest.find('"') {
                out.push(rest[..end].to_string());
            }
        } else if !trimmed.starts_with('#') {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Map an expired-session playlist request onto the equivalent URL from a
/// freshly resolved mmcdn master manifest.
///
/// mmcdn child playlists carry a `?session=<uuid>` that expires after a few
/// minutes; the upstream answers `403` with `x-reason: "w3: session_missed"`.
/// A fresh resolve returns a new master whose children carry a new session,
/// so map the requested rendition onto the fresh manifest and retry there.
async fn refresh_mmcdn_session_url(
    client: &wreq::Client,
    fresh_master: &str,
    requested: &str,
    referer: &str,
    cookie: Option<&str>,
    range: Option<&str>,
) -> Result<String, String> {
    let mut req = client
        .get(fresh_master)
        .header("Referer", referer)
        .header("Origin", "https://chaturbate.com")
        .header("User-Agent", crate::sites::BROWSER_UA)
        .header("Accept", "application/vnd.apple.mpegurl, */*")
        .header("Accept-Language", "en-US,en;q=0.9");
    if let Some(c) = cookie {
        req = req.header("Cookie", c);
    }
    if let Some(r) = range {
        req = req.header(header::RANGE, r);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("fresh master status {}", resp.status()));
    }
    let manifest = resp.text().await.map_err(|e| e.to_string())?;
    match_refreshed_playlist_url(&manifest, fresh_master, requested)
        .ok_or_else(|| "fresh master has no matching rendition".to_string())
}

/// Pick the URL in a freshly resolved master manifest that matches an
/// expired-session playlist request.
///
/// The requested rendition (`chunklist_<index>_<kind>`) is preferred; a
/// same-kind rendition is used as a fallback when the stream was re-cut.
fn match_refreshed_playlist_url(
    manifest: &str,
    fresh_master: &str,
    requested: &str,
) -> Option<String> {
    let base = url::Url::parse(fresh_master).ok();
    let Some(wanted) = playlist_rendition_key(requested) else {
        // A master-manifest request maps onto the fresh master directly.
        if requested.to_lowercase().contains(".m3u8") {
            return Some(fresh_master.to_string());
        }
        return None;
    };
    let wanted_kind = wanted.rsplit('_').next().unwrap_or_default().to_string();
    let mut fallback: Option<String> = None;
    for uri in playlist_child_uris(manifest) {
        let absolute = resolve_playlist_uri(&uri, base.as_ref());
        let Some(key) = playlist_rendition_key(&absolute) else {
            continue;
        };
        if key == wanted {
            return Some(absolute);
        }
        if fallback.is_none() && key.rsplit('_').next().unwrap_or_default() == wanted_kind {
            fallback = Some(absolute);
        }
    }
    fallback
}

/// Proxy a remote media URL through the LAN server so the WebView can play
/// CDN streams that require a Referer (e.g. PornHub). Loopback-only use.
///
/// Supports HTTP Range (progressive seeking), vault cookies for gated CDNs,
/// and m3u8 rewriting so HLS segments also pass through this proxy.
async fn proxy_remote_media(
    State(state): State<ApiState>,
    headers: axum::http::HeaderMap,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Response, StatusCode> {
    use axum::body::Body;
    use axum::http::{header, HeaderValue};
    use axum::response::IntoResponse;
    use futures_util::StreamExt;

    let url = params.get("url").map(String::as_str).unwrap_or("").trim();
    if url.is_empty() || !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let referer = params
        .get("referer")
        .map(String::as_str)
        .unwrap_or("https://www.pornhub.com/")
        .to_string();

    // Determine the site from the referer to validate the target host and
    // select the correct vault cookie. Unknown sites get no cookie.
    let site = site_id_from_referer(&referer);

    // Validate that the target URL host is an allowed CDN for the referer site.
    // This prevents cookie exfiltration to attacker-controlled hosts.
    let host_allowed = site.is_some_and(|s| is_allowed_cdn_host(s, url));

    // mmcdn (Chaturbate edge) fingerprint-checks TLS: plain reqwest gets a
    // 403 even with the right UA/Referer/cookie, so mmcdn hosts go through
    // the Chrome-emulating client. Everything else keeps the cheap client.
    // Keyed on the target host itself (as before the referer-site gating):
    // segment hosts vary (edge*.live.mmcdn.com) and a referer-parse miss
    // must not silently downgrade the manifest/segments to plain reqwest.
    let is_mmcdn = url
        .parse::<url::Url>()
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| h == "mmcdn.com" || h.ends_with(".mmcdn.com"));

    let referer_host = url::Url::parse(&referer)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    let target_host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();

    // Only attach the vault cookie if the target host is validated for this site.
    // Scope the jar to cookies whose Netscape domain matches the referer host:
    // vault entries can contain cookies for unrelated domains (merged import or
    // yt-dlp rewriting the jar), and forwarding those to mmcdn pushes the
    // request headers past its size limit (HTTP 431 "Request Header Fields Too
    // Large") which froze live playback on Android.
    let cookie = params
        .get("cookie")
        .filter(|c| !c.is_empty())
        .cloned()
        .or_else(|| {
            if host_allowed {
                let site = site?;
                let host = referer_host.as_deref()?;
                state
                    .app
                    .vault
                    .cookie_header_for_host(site, host)
                    .ok()
                    .flatten()
            } else {
                None
            }
        });

    struct Upstream {
        status: StatusCode,
        content_type: String,
        content_length: Option<String>,
        content_range: Option<String>,
        accept_ranges: Option<String>,
        /// URL the body actually came from (may be a refreshed session URL).
        effective_url: String,
        /// HLS manifest body (rewritten into proxy URLs before returning).
        hls_text: Option<String>,
        /// Plain-text error body for failed upstream requests.
        error_text: Option<String>,
        /// Raw byte stream for non-HLS bodies.
        stream: Option<ProxiedStream>,
    }

    let upstream: Upstream = if is_mmcdn {
        // mmcdn rejects edge tokens that were already consumed and expires the
        // `?session=` id embedded in child playlists after a few minutes
        // (`403` + `x-reason: "w3: session_missed"`). Both surface as a
        // session error: re-resolve the room for a fresh edge URL and retry
        // the request against the fresh session.
        let client = crate::sites::adapters::chaturbate::impersonating_client()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
        let cookie_ref = cookie.as_deref();
        let mut retry_url = url.to_string();
        let mut retry_count: u32 = 0;
        loop {
            let mut req = client
                .get(&retry_url)
                .header("Referer", &referer)
                .header("Origin", "https://chaturbate.com")
                .header("User-Agent", crate::sites::BROWSER_UA)
                .header("Accept", "application/vnd.apple.mpegurl, */*")
                .header("Accept-Language", "en-US,en;q=0.9")
                .header("Sec-Fetch-Mode", "cors")
                .header("Sec-Fetch-Dest", "empty")
                .header("Sec-Fetch-Site", "cross-site")
                .header("Connection", "keep-alive");
            if let Some(c) = cookie_ref {
                req = req.header("Cookie", c);
            }
            if let Some(r) = range {
                req = req.header(header::RANGE, r);
            }
            tracing::debug!(
                "[media-proxy] mmcdn request host={target_host} cookie_bytes={}",
                cookie_ref.map(str::len).unwrap_or(0)
            );
            let response = req.send().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
            let status =
                StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            if status.is_success() {
                tracing::debug!("[media-proxy] mmcdn {status} {}", &url[..url.len().min(90)]);
                let ct = response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let cl = response
                    .headers()
                    .get(header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let cr = response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let ar = response
                    .headers()
                    .get(header::ACCEPT_RANGES)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let is_hls = retry_url.to_lowercase().contains(".m3u8")
                    || ct.contains("mpegurl")
                    || ct.contains("m3u8");
                if is_hls {
                    let text = response.text().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
                    break Upstream {
                        status,
                        content_type: ct,
                        content_length: cl,
                        content_range: cr,
                        accept_ranges: ar,
                        effective_url: retry_url,
                        hls_text: Some(text),
                        error_text: None,
                        stream: None,
                    };
                }
                let bytes_stream = response
                    .bytes_stream()
                    .map(|r| r.map_err(|e| std::io::Error::other(e.to_string())));
                break Upstream {
                    status,
                    content_type: ct,
                    content_length: cl,
                    content_range: cr,
                    accept_ranges: ar,
                    effective_url: retry_url,
                    hls_text: None,
                    error_text: None,
                    stream: Some(Box::pin(bytes_stream) as _),
                };
            }

            let x_reason = response
                .headers()
                .get("x-reason")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            tracing::warn!(
                "[media-proxy] mmcdn {status} host={target_host} reason={x_reason:?} cookie_bytes={}",
                cookie_ref.map(str::len).unwrap_or(0)
            );
            let upstream_body = response.text().await.unwrap_or_default();
            let error_text = if x_reason.is_empty() {
                upstream_body
            } else {
                format!("{x_reason}: {upstream_body}")
            };
            // `session_missed` (expired session id) and `session_duplicated`
            // (token already consumed) both mean "get a fresh edge URL".
            let is_session_error = x_reason.contains("session");
            if is_session_error && retry_count == 0 && site == Some("chaturbate") {
                retry_count += 1;
                tracing::warn!(
                    "[media-proxy] mmcdn session expired ({x_reason}), re-resolving stream URL for a fresh session"
                );
                let fresh = match state.app.resolve_livestream_urls(&referer).await {
                    Ok((fresh_master, _)) => fresh_master,
                    Err(e) => {
                        tracing::warn!("[media-proxy] failed to re-resolve stream URL: {e}");
                        break Upstream {
                            status,
                            content_type: String::new(),
                            content_length: None,
                            content_range: None,
                            accept_ranges: None,
                            effective_url: retry_url,
                            hls_text: None,
                            error_text: Some(error_text),
                            stream: None,
                        };
                    }
                };
                match refresh_mmcdn_session_url(
                    client, &fresh, &retry_url, &referer, cookie_ref, range,
                )
                .await
                {
                    Ok(next) => {
                        tracing::debug!(
                            "[media-proxy] retrying mmcdn request with a freshly resolved session URL"
                        );
                        retry_url = next;
                        continue;
                    }
                    Err(e) => {
                        tracing::warn!("[media-proxy] failed to refresh mmcdn session: {e}");
                        break Upstream {
                            status,
                            content_type: String::new(),
                            content_length: None,
                            content_range: None,
                            accept_ranges: None,
                            effective_url: retry_url,
                            hls_text: None,
                            error_text: Some(error_text),
                            stream: None,
                        };
                    }
                }
            }
            break Upstream {
                status,
                content_type: String::new(),
                content_length: None,
                content_range: None,
                accept_ranges: None,
                effective_url: retry_url,
                hls_text: None,
                error_text: Some(error_text),
                stream: None,
            };
        }
    } else {
        let client = reqwest::Client::builder()
            .user_agent(crate::sites::BROWSER_UA)
            .build()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let mut req = client.get(url).header("Referer", &referer);
        if let Some(ref cookie) = cookie {
            req = req.header("Cookie", cookie.as_str());
        }
        if let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
            req = req.header(header::RANGE, range);
        }
        let response = req.send().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
        let status =
            StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let ct = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let cl = response
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let cr = response
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let ar = response
            .headers()
            .get(header::ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        // Only a *successful* response is a manifest. A failed upstream (403
        // from a gated CDN, 404) must surface as an error, not as a playlist
        // whose body is an error page.
        let is_hls = status.is_success()
            && (url.to_lowercase().contains(".m3u8")
                || ct.contains("mpegurl")
                || ct.contains("m3u8"));
        if is_hls {
            let text = response.text().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
            Upstream {
                status,
                content_type: ct,
                content_length: cl,
                content_range: cr,
                accept_ranges: ar,
                effective_url: url.to_string(),
                hls_text: Some(text),
                error_text: None,
                stream: None,
            }
        } else {
            let bytes_stream = response
                .bytes_stream()
                .map(|r| r.map_err(|e| std::io::Error::other(e.to_string())));
            Upstream {
                status,
                content_type: ct,
                content_length: cl,
                content_range: cr,
                accept_ranges: ar,
                effective_url: url.to_string(),
                hls_text: None,
                error_text: None,
                stream: Some(Box::pin(bytes_stream) as _),
            }
        }
    };

    if let Some(text) = upstream.hls_text {
        let port = state
            .app
            .db
            .get_settings()
            .map(|s| s.lan_port)
            .unwrap_or(8787);
        // Propagate the token the caller already presented on this proxy
        // request into rewritten segment URLs, so secondary (read-scope)
        // LAN callers keep using their own token instead of the primary.
        // When no token was presented (loopback media loads, or a tokenless
        // server), fall back to the server token: segment requests are
        // unauthenticated WebView fetches, and tokenless segment URLs fail
        // auth and freeze the player on the poster frame.
        let presented = params.get("token").cloned().unwrap_or_default();
        let proxy_token = if presented.is_empty() {
            state.token.clone()
        } else {
            presented
        };
        // Cookie is re-attached from the vault on each segment request via referer.
        // Resolve relative playlist URIs against the URL the body came from —
        // after a session refresh that is a *different* edge host than the
        // one originally requested.
        let rewritten =
            rewrite_m3u8_for_proxy(&text, &upstream.effective_url, &referer, port, &proxy_token);
        let mut response = rewritten.into_response();
        *response.status_mut() = upstream.status;
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/vnd.apple.mpegurl"),
        );
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return Ok(response);
    }

    // Non-HLS body: stream the upstream bytes through, or return the upstream
    // error verbatim. A failed upstream (expired CDN session, 403, 404) must
    // never panic — the player needs the HTTP status to recover, and a panic
    // here kills the connection and leaves the UI frozen on its poster.
    let mut response = match upstream.stream {
        Some(stream) => Body::from_stream(stream).into_response(),
        None => {
            let body = match upstream.error_text {
                Some(text) => text,
                None => format!("upstream request failed ({})", upstream.status),
            };
            (upstream.status, body).into_response()
        }
    };
    *response.status_mut() = upstream.status;
    if !upstream.content_type.is_empty() {
        if let Ok(v) = HeaderValue::from_str(&upstream.content_type) {
            response.headers_mut().insert(header::CONTENT_TYPE, v);
        }
    }
    if let Some(len) = upstream.content_length {
        if let Ok(v) = HeaderValue::from_str(&len) {
            response.headers_mut().insert(header::CONTENT_LENGTH, v);
        }
    }
    if let Some(cr) = upstream.content_range {
        if let Ok(v) = HeaderValue::from_str(&cr) {
            response.headers_mut().insert(header::CONTENT_RANGE, v);
        }
    }
    if let Some(ar) = upstream.accept_ranges {
        if let Ok(v) = HeaderValue::from_str(&ar) {
            response.headers_mut().insert(header::ACCEPT_RANGES, v);
        }
    } else {
        response
            .headers_mut()
            .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// Site whose vault cookies the proxy may attach, from the Referer it was
/// given. Unknown sites get none (never another site's cookies).
fn site_id_from_referer(referer: &str) -> Option<&'static str> {
    let host = url::Url::parse(referer)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))?;
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    [
        ("pornhub.com", "pornhub"),
        ("xvideos.com", "xvideos"),
        ("xhamster.com", "xhamster"),
        ("xnxx.com", "xnxx"),
        ("youporn.com", "youporn"),
        ("redgifs.com", "redgifs"),
        ("eporner.com", "eporner"),
        ("thethothub.com", "thothub"),
        ("thisvid.com", "thisvid"),
        ("chaturbate.com", "chaturbate"),
        ("stripchat.com", "stripchat"),
    ]
    .into_iter()
    .find(|(domain, _)| host == *domain || host.ends_with(&format!(".{domain}")))
    .map(|(_, site)| site)
}

/// Validate that the target URL host is an allowed CDN for the given site.
/// Returns true if the cookie may be attached, false otherwise.
fn is_allowed_cdn_host(site: &str, target_url: &str) -> bool {
    let target_host = match url::Url::parse(target_url) {
        Ok(u) => match u.host_str() {
            Some(h) => h.to_ascii_lowercase(),
            None => return false,
        },
        Err(_) => return false,
    };

    match site {
        // Chaturbate uses mmcdn.com edge servers
        "chaturbate" => target_host == "mmcdn.com" || target_host.ends_with(".mmcdn.com"),
        // Stripchat uses its own CDN domains
        "stripchat" => {
            target_host == "media.stripchat.com"
                || target_host.ends_with(".media.stripchat.com")
                || target_host == "stripchat.com"
                || target_host.ends_with(".stripchat.com")
        }
        // PornHub CDN domains
        "pornhub" => {
            target_host == "cdn.pornhub.com"
                || target_host.ends_with(".cdn.pornhub.com")
                || target_host == "pornhub.com"
                || target_host.ends_with(".pornhub.com")
        }
        // XVideos CDN domains
        "xvideos" => {
            target_host == "cdn.xvideos.com"
                || target_host.ends_with(".cdn.xvideos.com")
                || target_host == "xvideos.com"
                || target_host.ends_with(".xvideos.com")
        }
        // xHamster CDN domains
        "xhamster" => {
            target_host == "cdn.xhamster.com"
                || target_host.ends_with(".cdn.xhamster.com")
                || target_host == "xhamster.com"
                || target_host.ends_with(".xhamster.com")
        }
        // XNXX CDN domains
        "xnxx" => {
            target_host == "cdn.xnxx.com"
                || target_host.ends_with(".cdn.xnxx.com")
                || target_host == "xnxx.com"
                || target_host.ends_with(".xnxx.com")
        }
        // YouPorn CDN domains
        "youporn" => {
            target_host == "cdn.youporn.com"
                || target_host.ends_with(".cdn.youporn.com")
                || target_host == "youporn.com"
                || target_host.ends_with(".youporn.com")
        }
        // RedGifs CDN domains
        "redgifs" => {
            target_host == "media.redgifs.com"
                || target_host.ends_with(".media.redgifs.com")
                || target_host == "thumbs.redgifs.com"
                || target_host.ends_with(".thumbs.redgifs.com")
                || target_host == "redgifs.com"
                || target_host.ends_with(".redgifs.com")
        }
        // Eporner CDN domains
        "eporner" => {
            target_host == "cdn.eporner.com"
                || target_host.ends_with(".cdn.eporner.com")
                || target_host == "eporner.com"
                || target_host.ends_with(".eporner.com")
        }
        // ThotHub CDN domains
        "thothub" => {
            target_host == "cdn.thethothub.com"
                || target_host.ends_with(".cdn.thethothub.com")
                || target_host == "thethothub.com"
                || target_host.ends_with(".thethothub.com")
        }
        // ThisVid CDN domains
        "thisvid" => {
            target_host == "cdn.thisvid.com"
                || target_host.ends_with(".cdn.thisvid.com")
                || target_host == "thisvid.com"
                || target_host.ends_with(".thisvid.com")
        }
        _ => false,
    }
}

fn rewrite_m3u8_for_proxy(
    body: &str,
    playlist_url: &str,
    referer: &str,
    port: u16,
    token: &str,
) -> String {
    let base = url::Url::parse(playlist_url).ok();
    body.lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                if let Some(rewritten) =
                    rewrite_m3u8_tag_uris(line, base.as_ref(), referer, port, token)
                {
                    return rewritten;
                }
                return line.to_string();
            }
            let absolute = resolve_playlist_uri(trimmed, base.as_ref());
            proxy_media_url(&absolute, referer, token, port)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn rewrite_m3u8_tag_uris(
    line: &str,
    base: Option<&url::Url>,
    referer: &str,
    port: u16,
    token: &str,
) -> Option<String> {
    if !line.contains("URI=\"") {
        return None;
    }
    let mut out = line.to_string();
    let mut search_from = 0;
    while let Some(rel) = out[search_from..].find("URI=\"") {
        let start = search_from + rel + 5;
        let Some(end_rel) = out[start..].find('"') else {
            break;
        };
        let end = start + end_rel;
        let uri = &out[start..end];
        if uri.starts_with("http://127.0.0.1") || uri.starts_with("http://localhost") {
            search_from = end + 1;
            continue;
        }
        let absolute = resolve_playlist_uri(uri, base);
        let proxied = proxy_media_url(&absolute, referer, token, port);
        out.replace_range(start..end, &proxied);
        search_from = start + proxied.len() + 1;
    }
    Some(out)
}

fn resolve_playlist_uri(uri: &str, base: Option<&url::Url>) -> String {
    if uri.starts_with("http://") || uri.starts_with("https://") {
        return uri.to_string();
    }
    if let Some(base) = base {
        if let Ok(joined) = base.join(uri) {
            return joined.to_string();
        }
    }
    uri.to_string()
}

/// Build a proxy URL for a remote CDN stream. `token` is appended as the
/// `token` query param when non-empty so the unauthenticated-surface loopback
/// server accepts the request (WebView media loads cannot set headers).
pub(crate) fn proxy_media_url_public(url: &str, referer: &str, token: &str, port: u16) -> String {
    proxy_media_url(url, referer, token, port)
}

fn proxy_media_url(url: &str, referer: &str, token: &str, port: u16) -> String {
    let auth = if token.is_empty() {
        String::new()
    } else {
        format!("&token={}", encode_query_component(token))
    };
    format!(
        "http://127.0.0.1:{port}/api/media/proxy?url={}&referer={}{}",
        encode_query_component(url),
        encode_query_component(referer),
        auth
    )
}

fn encode_query_component(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Deserialize)]
struct EnsurePerformerBody {
    name: String,
}

async fn ensure_performer(
    State(state): State<ApiState>,
    Json(body): Json<EnsurePerformerBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let performer = state
        .app
        .ensure_performer(&body.name)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(performer)))
}

#[derive(Deserialize)]
struct MergePerformersBody {
    keep_id: String,
    source_id: String,
}

async fn merge_performers(
    State(state): State<ApiState>,
    Json(body): Json<MergePerformersBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .merge_performers(&body.keep_id, &body.source_id)
        .map_err(|e| match e {
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(serde_json::json!(result)))
}

#[derive(Deserialize)]
struct SetTagParentBody {
    parent_id: Option<String>,
}

async fn set_tag_parent(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<SetTagParentBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let tag = state
        .app
        .set_tag_parent(&id, body.parent_id.as_deref())
        .map_err(|e| match e {
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(serde_json::json!(tag)))
}

async fn export_library_metadata(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let export = state
        .app
        .export_library_metadata()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(export)))
}

#[derive(Deserialize)]
struct SetPerformerImageBody {
    image: Option<String>,
}

async fn set_performer_image(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<SetPerformerImageBody>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .set_performer_image(&id, body.image.as_deref())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct SetPerformerAttributesBody {
    cup_size: Option<String>,
    hair_color: Option<String>,
}

#[derive(Deserialize)]
struct SetPerformerAliasesBody {
    aliases: Vec<String>,
}

async fn set_performer_aliases(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<SetPerformerAliasesBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let aliases = state
        .app
        .set_performer_aliases(&id, &body.aliases)
        .map_err(|e| match e {
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(serde_json::json!({ "aliases": aliases })))
}

async fn set_performer_attributes(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<SetPerformerAttributesBody>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .update_performer_attributes(&id, body.cup_size.as_deref(), body.hair_color.as_deref())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn probe_scene_metadata(
    Path(id): Path<String>,
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scene = state
        .app
        .probe_scene_metadata(&id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(scene)))
}

async fn transcode_scenes(
    State(state): State<ApiState>,
    Json(body): Json<crate::models::TranscodeScenesRequest>,
) -> Result<Json<crate::models::TranscodeScenesResult>, StatusCode> {
    let result = state
        .app
        .transcode_scenes(body)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(result))
}

async fn clear_scene_thumb(
    Path(id): Path<String>,
    State(state): State<ApiState>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .clear_scene_thumb(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ThumbFrameBody {
    position_secs: f64,
}

async fn set_scene_thumb_from_frame(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<ThumbFrameBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scene = state
        .app
        .set_scene_thumb_from_frame(&id, body.position_secs)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(scene)))
}

#[derive(Deserialize)]
struct ThumbUrlBody {
    url: String,
}

async fn set_scene_thumb_from_url(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<ThumbUrlBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scene = state
        .app
        .set_scene_thumb_from_url(&id, &body.url)
        .await
        .map_err(|e| match e {
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(serde_json::json!(scene)))
}

#[derive(Deserialize)]
struct ThumbUploadBody {
    /// Data URL (`data:image/…;base64,…`) or raw base64 image bytes.
    image: String,
}

async fn set_scene_thumb_from_image(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<ThumbUploadBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scene = state
        .app
        .set_scene_thumb_from_image(&id, &body.image)
        .map_err(|e| match e {
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(serde_json::json!(scene)))
}

async fn probe_library_durations(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .probe_library_durations(2)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn list_orphan_sidecars(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let orphans = state
        .app
        .list_orphan_sidecars()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(orphans)))
}

async fn apply_naming_template(
    State(state): State<ApiState>,
    Json(body): Json<crate::models::ApplyNamingRequest>,
) -> Result<Json<crate::models::ApplyNamingResult>, StatusCode> {
    let result = state
        .app
        .apply_naming_template(body)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(result))
}

/// Q43: thumbnail sidecar cache totals for the Settings storage row.
async fn thumb_cache_stats(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let stats = state
        .app
        .thumb_cache_stats()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(stats)))
}

/// Single-pass orphan + thumb-cache scan for Settings → Library.
async fn library_storage_stats(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let stats = state
        .app
        .library_storage_stats()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(stats)))
}

/// #4: delete a single orphan sidecar (confined to library root).
async fn delete_orphan_sidecar(
    State(state): State<ApiState>,
    Query(params): Query<DeleteOrphanQuery>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .delete_orphan_sidecar(&params.path)
        .map_err(|e| match e {
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct DeleteOrphanQuery {
    path: String,
}

async fn network_state(
    State(state): State<ApiState>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let connection_type = body
        .get("connection_type")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let metered = body
        .get("metered")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    state
        .app
        .network_monitor
        .set_connection_type(&connection_type);
    state.app.network_monitor.set_metered(metered);
    let monitor = state.app.network_monitor.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = monitor.check_and_update_downloads().await {
            tracing::warn!("[network] failed to update downloads: {}", e);
        }
    });
    Ok(Json(serde_json::json!({})))
}

async fn network_info(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    Ok(Json(serde_json::json!({
        "connection_type": state.app.network_monitor.connection_type(),
        "metered": state.app.network_monitor.is_metered(),
    })))
}

#[derive(Deserialize)]
struct LibraryFilterBody {
    #[serde(flatten)]
    filter: crate::models::SceneFilter,
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    offset: Option<i64>,
}

async fn list_scenes_with_filter(
    State(state): State<ApiState>,
    Json(body): Json<LibraryFilterBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scenes = state
        .app
        .list_scenes_with_filter(&body.filter, body.limit, body.offset)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(scenes)))
}

async fn ffmpeg_status(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let status = state
        .app
        .ffmpeg_status()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(status)))
}

async fn binary_versions(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let versions = state
        .app
        .binary_versions()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(versions)))
}

async fn diagnostics(State(state): State<ApiState>) -> Result<Json<serde_json::Value>, StatusCode> {
    let data = state
        .app
        .get_diagnostics()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(data)))
}

async fn list_logs(
    State(_state): State<ApiState>,
    Query(q): Query<GetLogsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let limit = q.limit.unwrap_or(200).min(1000) as usize;
    let entries = crate::log_buffer::LogBuffer::instance().get_recent(limit);
    Ok(Json(serde_json::json!(entries)))
}

async fn clear_logs_route(State(_state): State<ApiState>) -> Result<StatusCode, StatusCode> {
    crate::log_buffer::LogBuffer::instance().clear();
    Ok(StatusCode::NO_CONTENT)
}

async fn suggest_scene_tags_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let (performers, tags) = state
        .app
        .suggest_scene_tags(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(
        serde_json::json!({ "performers": performers, "tags": tags }),
    ))
}

async fn list_studios_lan(
    State(state): State<ApiState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let query = q.get("q").map(|s| s.as_str());
    let studios = state
        .app
        .list_studios(query)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(studios)))
}

async fn list_studio_scenes_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scenes = state.app.list_scenes_for_studio(&id).map_err(|e| match e {
        crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
    Ok(Json(serde_json::json!(scenes)))
}

async fn list_collections_lan(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let collections = state
        .app
        .list_collections()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(collections)))
}

async fn create_collection_lan(
    State(state): State<ApiState>,
    Json(req): Json<crate::models::CreateCollectionRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let id = state
        .app
        .create_collection(req)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "id": id })))
}

async fn delete_collection_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .delete_collection(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update_collection_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<crate::models::UpdateCollectionRequest>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .update_collection(&id, req)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_collection_scenes_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scenes = state
        .app
        .list_collection_scenes(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(scenes)))
}

async fn reorder_collection_scenes_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<StatusCode, StatusCode> {
    let scene_ids: Vec<String> = body
        .get("scene_ids")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .ok_or(StatusCode::BAD_REQUEST)?;
    state
        .app
        .reorder_collection_scenes(&id, &scene_ids)
        .map_err(|e| match e {
            crate::error::AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            crate::error::AppError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn export_collection_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(req): Query<crate::models::ExportCollectionRequest>,
) -> Result<axum::response::Response, StatusCode> {
    let result = state
        .app
        .export_collection(id, req)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{}\"", result.filename)
            .parse()
            .unwrap(),
    );
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        "audio/x-mpegurl".parse().unwrap(),
    );

    Ok((headers, result.content).into_response())
}

async fn add_scene_to_collection_lan(
    State(state): State<ApiState>,
    Path((collection_id, scene_id)): Path<(String, String)>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .add_scene_to_collection(&scene_id, &collection_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_scene_from_collection_lan(
    State(state): State<ApiState>,
    Path((collection_id, scene_id)): Path<(String, String)>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .remove_scene_from_collection(&scene_id, &collection_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn scene_collection_ids_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let ids = state
        .app
        .scene_collection_ids(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(ids)))
}

async fn clear_all_thumbs(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .clear_all_thumbs()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

#[derive(Deserialize)]
struct RecordWatchBody {
    position_secs: f64,
    duration_secs: f64,
}

async fn record_watch_progress(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<RecordWatchBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let progress = state
        .app
        .record_watch_progress(&id, body.position_secs, body.duration_secs)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(progress)))
}

async fn get_watch_progress(
    Path(id): Path<String>,
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let progress = state
        .app
        .get_watch_progress(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(progress)))
}

async fn list_watch_progress(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let all = state
        .app
        .list_watch_progress()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(all)))
}

async fn mark_watched(
    State(state): State<ApiState>,
    Json(body): Json<crate::models::MarkWatchedRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .mark_watched(&body.scene_ids, body.watched)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn list_watched_urls(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let urls = state
        .app
        .list_watched_source_urls()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(urls)))
}

async fn save_search(
    State(state): State<ApiState>,
    Json(body): Json<crate::models::SaveSearchRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let saved = state
        .app
        .create_saved_search(&body)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(saved)))
}

async fn list_saved_searches(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let all = state
        .app
        .list_saved_searches()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(all)))
}

async fn delete_saved_search(
    Path(id): Path<String>,
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let deleted = state
        .app
        .delete_saved_search(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(deleted)))
}

async fn check_saved_search(
    Path(id): Path<String>,
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .check_saved_search(&id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn update_saved_search(
    Path(id): Path<String>,
    State(state): State<ApiState>,
    Json(body): Json<crate::models::UpdateSavedSearchRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Review: only unknown ids are 404; DB failures are 500.
    let updated = state
        .app
        .set_saved_search_auto_queue(&id, body.auto_queue)
        .map_err(|e| match e {
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(serde_json::json!(updated)))
}

async fn poll_watchlist(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .poll_watchlist_once()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn watchlist_status(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let status = state
        .app
        .watchlist_status()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(status)))
}

async fn dismiss_saved_search_news(
    Path(id): Path<String>,
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let dismissed = state
        .app
        .dismiss_saved_search_news(&id)
        .map_err(|e| match e {
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok(Json(serde_json::json!(dismissed)))
}

async fn list_stashbox_lan(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Never leak API keys over LAN: has_key flag only.
    let endpoints = state
        .app
        .list_stashbox_endpoints()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(endpoints)))
}

#[derive(Deserialize)]
struct SaveStashboxBody {
    id: Option<String>,
    name: String,
    endpoint: String,
    api_key: Option<String>,
}

async fn save_stashbox_lan(
    State(state): State<ApiState>,
    Json(body): Json<SaveStashboxBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let saved = state
        .app
        .save_stashbox_endpoint(
            body.id.as_deref(),
            &body.name,
            &body.endpoint,
            body.api_key.as_deref(),
        )
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(serde_json::json!(saved)))
}

async fn delete_stashbox_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .app
        .delete_stashbox_endpoint(&id)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn test_stashbox_lan(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let name = state
        .app
        .test_stashbox_endpoint(&id)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!({ "account": name })))
}

#[derive(Deserialize)]
struct QueryStashBody {
    scene_id: Option<String>,
    title: Option<String>,
    endpoint_id: Option<String>,
    fingerprint_only: Option<bool>,
}

async fn query_stashdb_lan(
    State(state): State<ApiState>,
    Json(body): Json<QueryStashBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let fingerprint_only = body.fingerprint_only.unwrap_or(false);
    let matches = if let Some(scene_id) = body.scene_id.as_deref() {
        state
            .app
            .query_stashdb_for_scene(scene_id, body.endpoint_id.as_deref(), fingerprint_only)
            .await
    } else if let Some(title) = body.title.as_deref() {
        state
            .app
            .search_stashdb_scenes(title, body.endpoint_id.as_deref())
            .await
    } else {
        return Err((StatusCode::BAD_REQUEST, "scene_id or title required".into()));
    }
    .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!(matches)))
}

#[derive(Deserialize)]
struct UnenrichedQuery {
    limit: Option<u32>,
}

async fn list_unenriched_lan(
    State(state): State<ApiState>,
    Query(q): Query<UnenrichedQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let result = state
        .app
        .list_unenriched_scenes(q.limit.unwrap_or(25))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(result)))
}

async fn search_stashdb_scenes_lan(
    State(state): State<ApiState>,
    Json(body): Json<QueryStashBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let title = body.title.as_deref().unwrap_or("");
    let matches = state
        .app
        .search_stashdb_scenes(title, body.endpoint_id.as_deref())
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!(matches)))
}

#[derive(Deserialize)]
struct SearchPerformerBody {
    name: String,
    endpoint_id: Option<String>,
}

async fn search_stashdb_performers_lan(
    State(state): State<ApiState>,
    Json(body): Json<SearchPerformerBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let matches = state
        .app
        .search_stashdb_performers(&body.name, body.endpoint_id.as_deref())
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!(matches)))
}

async fn apply_stashdb_lan(
    State(state): State<ApiState>,
    Json(body): Json<crate::models::ApplyStashMatchRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let scene = state
        .app
        .apply_stashdb_match(&body)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!(scene)))
}

#[derive(Deserialize)]
struct SubmitFingerprintsBody {
    scene_id: String,
    endpoint_id: Option<String>,
}

async fn submit_stashdb_lan(
    State(state): State<ApiState>,
    Json(body): Json<SubmitFingerprintsBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let result = state
        .app
        .submit_stashdb_fingerprints(&body.scene_id, body.endpoint_id.as_deref())
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!(result)))
}

#[derive(Deserialize)]
struct LinkPerformerBody {
    performer_id: String,
    stash_id: String,
    image: Option<String>,
    aliases: Option<Vec<String>>,
}

async fn link_performer_lan(
    State(state): State<ApiState>,
    Json(body): Json<LinkPerformerBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let performer = state
        .app
        .link_performer_stash(
            &body.performer_id,
            &body.stash_id,
            body.image.as_deref(),
            body.aliases.as_deref().unwrap_or(&[]),
        )
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(serde_json::json!(performer)))
}

fn parse_kind(s: &str) -> AppResult<crate::models::BrowseKind> {
    use crate::models::BrowseKind;
    Ok(match s {
        "tag" => BrowseKind::Tag,
        "model" => BrowseKind::Model,
        "channel" => BrowseKind::Channel,
        "search" => BrowseKind::Search,
        "video" => BrowseKind::Video,
        "category" => BrowseKind::Category,
        "livestream" => BrowseKind::Livestream,
        _ => return Err(AppError::InvalidInput(format!("unknown kind: {s}"))),
    })
}

fn parse_orientation(s: &str) -> AppResult<crate::models::BrowseOrientation> {
    use crate::models::BrowseOrientation;
    Ok(match s {
        "straight" => BrowseOrientation::Straight,
        "gay" => BrowseOrientation::Gay,
        "lesbian" => BrowseOrientation::Lesbian,
        "transgender" => BrowseOrientation::Transgender,
        _ => {
            return Err(AppError::InvalidInput(format!("unknown orientation: {s}")));
        }
    })
}

pub fn generate_token() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    (0..32)
        .map(|_| {
            let idx = rng.gen_range(0..62);
            b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"[idx] as char
        })
        .collect()
}

#[cfg(test)]
mod scenes_query_alias_tests {
    use super::{
        scene_filter_from_query, scenes_limit_offset, scenes_query_wants_filter, split_csv_names,
        ScenesQuery,
    };

    #[test]
    fn page_per_page_maps_to_limit_offset() {
        let q = ScenesQuery {
            page: Some(3),
            per_page: Some(25),
            ..Default::default()
        };
        assert_eq!(scenes_limit_offset(&q), (Some(25), Some(50)));
    }

    #[test]
    fn page_defaults_to_one_and_clamps_per_page() {
        let q = ScenesQuery {
            per_page: Some(999),
            ..Default::default()
        };
        assert_eq!(scenes_limit_offset(&q), (Some(200), Some(0)));
    }

    #[test]
    fn explicit_offset_wins_over_page_math() {
        let q = ScenesQuery {
            page: Some(2),
            per_page: Some(10),
            offset: Some(7),
            ..Default::default()
        };
        assert_eq!(scenes_limit_offset(&q), (Some(10), Some(7)));
    }

    #[test]
    fn classic_limit_offset_unchanged_without_page_aliases() {
        let q = ScenesQuery {
            limit: Some(40),
            offset: Some(80),
            ..Default::default()
        };
        assert_eq!(scenes_limit_offset(&q), (Some(40), Some(80)));
    }

    #[test]
    fn csv_names_trim_and_drop_empties() {
        assert_eq!(
            split_csv_names(Some(" Alice , ,Bob ")),
            vec!["Alice".to_string(), "Bob".to_string()]
        );
        assert!(split_csv_names(Some("  , ")).is_empty());
        assert!(split_csv_names(None).is_empty());
    }

    #[test]
    fn filter_aliases_build_scene_filter() {
        let q = ScenesQuery {
            min_duration: Some(120),
            min_rating: Some(4),
            hide_watched: Some(true),
            tag: Some("outdoor,solo".into()),
            performer: Some("Ada".into()),
            cup_size: Some("C".into()),
            hair_color: Some("blonde".into()),
            ..Default::default()
        };
        assert!(scenes_query_wants_filter(&q));
        let f = scene_filter_from_query(&q);
        assert_eq!(f.min_duration, Some(120));
        assert_eq!(f.min_rating, Some(4));
        assert!(f.hide_watched);
        assert_eq!(f.tag_names, vec!["outdoor".to_string(), "solo".to_string()]);
        assert_eq!(f.performer_names, vec!["Ada".to_string()]);
        assert_eq!(f.performer_cup.as_deref(), Some("C"));
        assert_eq!(f.performer_hair.as_deref(), Some("blonde"));
    }

    #[test]
    fn plain_search_query_does_not_force_filter_path() {
        let q = ScenesQuery {
            q: Some("hello".into()),
            page: Some(1),
            per_page: Some(20),
            ..Default::default()
        };
        assert!(!scenes_query_wants_filter(&q));
    }
}

#[cfg(test)]
mod referer_tests {
    use super::site_id_from_referer as site;

    #[test]
    fn proxy_cookies_only_for_the_referer_site() {
        assert_eq!(site("https://www.eporner.com/"), Some("eporner"));
        assert_eq!(site("https://www.pornhub.com/"), Some("pornhub"));
        assert_eq!(site("https://de.xhamster.com/videos/x"), Some("xhamster"));
        assert_eq!(site("https://thethothub.com/"), Some("thothub"));
        // Unknown or look-alike hosts get no cookies at all.
        assert_eq!(site("https://example.com/"), None);
        assert_eq!(site("https://pornhub.com.evil.example/"), None);
        assert_eq!(site("not a url"), None);
    }
}

#[cfg(test)]
mod loopback_scope_tests {
    use super::loopback_route_allowed as allowed;
    use axum::http::Method;

    #[test]
    fn loopback_serves_media_and_health_only() {
        // What the WebView actually loads.
        assert!(allowed(&Method::GET, "/api/health"));
        assert!(allowed(&Method::GET, "/api/scenes/abc/media"));
        assert!(allowed(&Method::HEAD, "/api/scenes/abc/thumb"));
        assert!(allowed(&Method::GET, "/api/scenes/abc/storyboard"));
        assert!(allowed(&Method::GET, "/api/scenes/abc/subtitles"));
        assert!(allowed(&Method::GET, "/api/scenes/abc/subtitles/en"));
        assert!(allowed(&Method::GET, "/api/files/stream"));
        assert!(allowed(&Method::GET, "/api/media/proxy"));

        // App data and mutations must stay on the authenticated LAN server.
        for path in [
            "/api/settings",
            "/api/cookies",
            "/api/cookies/pornhub",
            "/api/downloads",
            "/api/downloads/bulk",
            "/api/scenes",
            "/api/scenes/abc",
            "/api/scenes/batch",
            "/api/scenes/watch",
            "/api/files",
            "/api/media/resolve",
            "/api/media/comments",
            "/api/media/stream-url",
            "/api/media/livestream",
            "/api/library/scan",
        ] {
            assert!(!allowed(&Method::GET, path), "GET {path} must be blocked");
        }
        assert!(!allowed(&Method::POST, "/api/media/livestream"));
        assert!(!allowed(&Method::DELETE, "/api/scenes/abc/media"));
        assert!(!allowed(&Method::PUT, "/api/settings"));
    }
}

#[cfg(test)]
mod mmcdn_session_tests {
    use super::{match_refreshed_playlist_url, playlist_child_uris, playlist_rendition_key};

    const MASTER: &str = "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio_aac_96\",NAME=\"Audio_200_4\",DEFAULT=YES,AUTOSELECT=YES,CHANNELS=\"2\",URI=\"/v1/edge/streams/origin.room.STREAMID/chunklist_4_audio_16512312507142425092_llhls.m3u8?session=NEW-SESSION\"\n\n#EXT-X-STREAM-INF:BANDWIDTH=896000,RESOLUTION=640x360\n/v1/edge/streams/origin.room.STREAMID/chunklist_0_video_16512312507142425092_llhls.m3u8?session=NEW-SESSION\n#EXT-X-STREAM-INF:BANDWIDTH=1696000,RESOLUTION=960x540\n/v1/edge/streams/origin.room.STREAMID/chunklist_1_video_16512312507142425092_llhls.m3u8?session=NEW-SESSION\n";

    #[test]
    fn rendition_key_ignores_host_and_session() {
        let url = "https://edge18-ams.live.mmcdn.com/v1/edge/streams/origin.room.ABC/chunklist_0_video_16512312507142425092_llhls.m3u8?session=stale";
        assert_eq!(
            playlist_rendition_key(url).as_deref(),
            Some("chunklist_0_video")
        );
        let audio = "https://edge18-ams.live.mmcdn.com/v1/edge/streams/origin.room.ABC/chunklist_5_audio_16512312507142425092_llhls.m3u8?session=stale";
        assert_eq!(
            playlist_rendition_key(audio).as_deref(),
            Some("chunklist_5_audio")
        );
        // The master manifest itself has no rendition key.
        assert_eq!(
            playlist_rendition_key("https://edge18-ams.live.mmcdn.com/v1/edge/streams/origin.room.ABC/llhls.m3u8?token=jwt"),
            None
        );
    }

    #[test]
    fn child_uris_cover_lines_and_tag_attributes() {
        let uris = playlist_child_uris(MASTER);
        assert!(uris.iter().any(|u| u.contains("chunklist_4_audio")));
        assert!(uris.iter().any(|u| u.contains("chunklist_0_video")));
        assert!(uris.iter().any(|u| u.contains("chunklist_1_video")));
        assert_eq!(uris.len(), 3);
    }

    #[test]
    fn expired_session_maps_onto_the_fresh_manifest() {
        let fresh_master = "https://edge9-ams.live.mmcdn.com/v1/edge/streams/origin.room.STREAMID/llhls.m3u8?token=fresh-jwt";
        let requested = "https://edge18-ams.live.mmcdn.com/v1/edge/streams/origin.room.STREAMID/chunklist_0_video_16512312507142425092_llhls.m3u8?session=OLD-SESSION";
        let mapped = match_refreshed_playlist_url(MASTER, fresh_master, requested)
            .expect("same rendition must map onto the fresh manifest");
        assert!(mapped.starts_with("https://edge9-ams.live.mmcdn.com/"));
        assert!(mapped.contains("chunklist_0_video"));
        assert!(mapped.contains("session=NEW-SESSION"));
        assert!(!mapped.contains("OLD-SESSION"));
    }

    #[test]
    fn master_request_maps_onto_the_fresh_master() {
        let fresh_master = "https://edge9-ams.live.mmcdn.com/v1/edge/streams/origin.room.STREAMID/llhls.m3u8?token=fresh-jwt";
        let requested = "https://edge18-ams.live.mmcdn.com/v1/edge/streams/origin.room.STREAMID/llhls.m3u8?token=old-jwt";
        assert_eq!(
            match_refreshed_playlist_url(MASTER, fresh_master, requested).as_deref(),
            Some(fresh_master)
        );
    }

    #[test]
    fn segment_requests_are_not_mapped() {
        let fresh_master = "https://edge9-ams.live.mmcdn.com/v1/edge/streams/origin.room.STREAMID/llhls.m3u8?token=fresh-jwt";
        let requested = "https://edge18-ams.live.mmcdn.com/v1/edge/streams/origin.room.STREAMID/segment_1_video_16512312507142425092_llhls.m4s?session=OLD-SESSION";
        assert_eq!(
            match_refreshed_playlist_url(MASTER, fresh_master, requested),
            None
        );
    }
}

#[cfg(test)]
mod proxy_url_tests {
    use super::proxy_media_url;

    #[test]
    fn proxy_media_url_carries_the_loopback_token() {
        // Desktop tokenless server: no token fragment.
        assert_eq!(
            proxy_media_url("https://cdn/x.m3u8", "https://www.pornhub.com/", "", 8787),
            "http://127.0.0.1:8787/api/media/proxy?url=https%3A%2F%2Fcdn%2Fx.m3u8&referer=https%3A%2F%2Fwww.pornhub.com%2F"
        );
        // Loopback server: WebView media loads need the token as a query param.
        assert_eq!(
            proxy_media_url("https://cdn/x.m3u8", "https://www.pornhub.com/", "s3cr3t", 8787),
            "http://127.0.0.1:8787/api/media/proxy?url=https%3A%2F%2Fcdn%2Fx.m3u8&referer=https%3A%2F%2Fwww.pornhub.com%2F&token=s3cr3t"
        );
    }
}

#[cfg(test)]
mod public_lan_url_tests {
    use super::public_lan_url;

    #[test]
    fn prefers_archhive_public_url_env() {
        // SAFETY: test-only; process is single-threaded for this crate's unit tests.
        unsafe {
            std::env::set_var("ARCHHIVE_PUBLIC_URL", "http://192.168.1.10:8788/");
        }
        assert_eq!(public_lan_url(false, 8787), "http://192.168.1.10:8788");
        unsafe {
            std::env::remove_var("ARCHHIVE_PUBLIC_URL");
        }
        assert_eq!(public_lan_url(true, 8787), "http://127.0.0.1:8787");
    }
}
