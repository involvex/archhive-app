use crate::error::{AppError, AppResult};
use crate::models::{BrowseKind, BrowsePage, BrowseQuery, DownloadPlan, DownloadTool, MediaItem};
use crate::sites::{SiteAdapter, SiteContext};
use async_trait::async_trait;
use regex::Regex;
use tracing::info;
use uuid::Uuid;

const BASE: &str = "https://stripchat.com";
const SEPTAENT_BASE: &str = "https://go.septaent.com";

const MAX_ROOMS: usize = 48;

const RESERVED_USERNAMES: &[&str] = &[
    "api", "tags", "search", "embed", "auth", "login", "register", "about", "terms", "dmca", "faq",
    "pricing", "blog", "press",
];

fn is_valid_username(username: &str) -> bool {
    if username.len() < 2 || username.contains('.') {
        return false;
    }
    !RESERVED_USERNAMES.contains(&username)
}

pub struct StripchatAdapter;

#[async_trait]
impl SiteAdapter for StripchatAdapter {
    fn id(&self) -> &str {
        "stripchat"
    }

    fn display_name(&self) -> &str {
        "Stripchat"
    }

    fn base_url(&self) -> &str {
        BASE
    }

    fn supported_kinds(&self) -> Vec<BrowseKind> {
        vec![
            BrowseKind::Livestream,
            BrowseKind::Tag,
            BrowseKind::Search,
            BrowseKind::Model,
        ]
    }

    fn requires_cookies(&self) -> bool {
        true
    }

    async fn browse(&self, ctx: &SiteContext, query: BrowseQuery) -> AppResult<BrowsePage> {
        match query.kind {
            BrowseKind::Model => self.browse_model(ctx, query).await,
            BrowseKind::Livestream | BrowseKind::Tag | BrowseKind::Search => {
                self.browse_listing(ctx, query).await
            }
            _ => self.browse_listing(ctx, query).await,
        }
    }

    async fn resolve_stream_url(&self, ctx: &SiteContext, url: &str) -> AppResult<String> {
        // Try native parsing of __PRELOADED_STATE__ first (avoids yt-dlp bot-detection
        // issues on some clients/networks).
        if let Ok(native) = self.resolve_stream_url_native(ctx, url).await {
            return Ok(native);
        }
        match crate::sites::urls::resolve_cam_stream_url(ctx, self.id(), url).await {
            Ok(url) => Ok(url),
            Err(_e) => {
                // Fall back to the embed iframe URL — the player loads it in
                // an <iframe> for cam sites yt-dlp can't resolve directly.
                Ok(crate::sites::urls::derive_embed_url(url))
            }
        }
    }

    async fn resolve_download(
        &self,
        _ctx: &SiteContext,
        item: &MediaItem,
    ) -> AppResult<DownloadPlan> {
        Ok(DownloadPlan {
            url: item.url.clone(),
            output_template: "stripchat/%(uploader)s/%(title)s.%(ext)s".to_string(),
            tool: DownloadTool::YtDlp,
            title: Some(item.title.clone()),
            performers: item.performers.clone(),
            tags: item.tags.clone(),
            adapter_id: "stripchat".to_string(),
            thumbnail_url: item.thumbnail.clone(),
            duration: item.duration,
            channel: None,
            referer: None,
            initial_status: None,
            audio_url: None,
            max_duration_secs: None,
        })
    }
}

#[derive(Debug)]
struct PreloadedState {
    model_id: String,
    hosts: Vec<String>,
}

fn parse_preloaded_state_html(html: &str, username: &str) -> AppResult<PreloadedState> {
    // Try to find __PRELOADED_STATE__
    let re = Regex::new(r"(?s)<script\b[^>]*>\s*window\.__PRELOADED_STATE__\s*=(.+?)</script>")
        .map_err(|e| AppError::Other(format!("regex error: {e}")))?;
    let cap = re
        .captures(html)
        .and_then(|c| c.get(1))
        .ok_or_else(|| AppError::Other("Unable to extract data".to_string()))?;
    let mut json_str = cap.as_str().trim().to_string();
    if json_str.ends_with(';') {
        json_str.pop();
    }
    // Try to parse directly first
    let data: serde_json::Value = serde_json::from_str(&json_str)
        .or_else(|_| {
            let unescaped = crate::sites::urls::html_unescape(&json_str);
            serde_json::from_str(&unescaped)
        })
        .map_err(|_| AppError::Other("Unable to extract data".to_string()))?;

    let view = data
        .get("viewCam")
        .or_else(|| data.get("viewCamBase"))
        .ok_or_else(|| AppError::Other("Unable to extract data".to_string()))?;
    let model = view
        .get("model")
        .or_else(|| data.pointer("/viewCamBase/model"))
        .ok_or_else(|| AppError::Other("Unable to extract data".to_string()))?;

    // Public and ticket group shows also populate `viewCam.show`. Only an
    // in-progress private / spy / exclusive show is unwatchable.
    // A leftover `status: private` after the show ended is not an active
    // private show; the live/offline checks below decide that room.
    let show_ended = show_has_ended(view.get("show"));
    if active_private_show(view.get("show"))
        || (status_is_private(model.get("status")) && !show_ended)
    {
        return Err(AppError::Other("Model is in a private show".to_string()));
    }

    let is_live = model.get("isLive").and_then(|v| v.as_bool());
    let status = model.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let status_live = matches!(status, "public" | "groupShow");
    let status_offline = matches!(status, "off" | "offline" | "idle");
    let live = match is_live {
        Some(true) => true,
        Some(false) => false,
        None => status_live && !status_offline,
    };
    if !live || status_offline {
        return Err(AppError::Other(format!("{} is offline", username)));
    }

    let model_id = json_id(model.get("id"))
        .ok_or_else(|| AppError::Other("Unable to extract model id".to_string()))?;

    let hosts = collect_hls_hosts(&data);
    if hosts.is_empty() {
        return Err(AppError::Other("Unable to extract stream host".to_string()));
    }

    Ok(PreloadedState { model_id, hosts })
}

fn json_id(value: Option<&serde_json::Value>) -> Option<String> {
    let value = value?;
    if let Some(s) = value.as_str() {
        let s = s.trim();
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    value
        .as_u64()
        .or_else(|| value.as_i64().map(|n| n as u64))
        .map(|n| n.to_string())
}

fn status_is_private(status: Option<&serde_json::Value>) -> bool {
    matches!(
        status
            .and_then(|v| v.as_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("private" | "p2p" | "spy")
    )
}

/// True when `viewCam.show` describes a show that is still running and not
/// publicly watchable. Ended private shows and public/group/ticket shows are
/// not treated as private.
fn show_has_ended(show: Option<&serde_json::Value>) -> bool {
    let Some(show) = show.filter(|v| v.is_object()) else {
        return false;
    };
    show.get("isDeleted").and_then(|v| v.as_bool()) == Some(true)
        || show
            .get("endedAt")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.is_empty())
}

fn active_private_show(show: Option<&serde_json::Value>) -> bool {
    let Some(show) = show.filter(|v| v.is_object()) else {
        return false;
    };
    if show_has_ended(Some(show)) {
        return false;
    }
    let mode = show
        .get("mode")
        .or_else(|| show.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(mode.as_str(), "private" | "p2p" | "spy" | "exclusive")
}

fn push_host(hosts: &mut Vec<String>, host: &str) {
    let host = host.trim();
    if host.is_empty() || hosts.iter().any(|h| h == host) {
        return;
    }
    hosts.push(host.to_string());
}

fn push_host_array(hosts: &mut Vec<String>, value: Option<&serde_json::Value>) {
    let Some(items) = value.and_then(|v| v.as_array()) else {
        return;
    };
    for item in items {
        if let Some(s) = item.as_str() {
            push_host(hosts, s);
        }
    }
}

fn collect_hls_hosts(data: &serde_json::Value) -> Vec<String> {
    let mut hosts = Vec::new();
    for pointer in [
        "/config/data/features/featuresV2/hlsFallback/fallbackDomains",
        "/configV3/static/features/hlsFallback/fallbackDomains",
        "/configV3/static/featureSettings/hlsFallback/fallbackDomains",
    ] {
        push_host_array(&mut hosts, data.pointer(pointer));
    }
    for pointer in [
        "/config/data/hlsStreamHost",
        "/configV3/static/hlsStreamHost",
        "/configV3/initialCommon/hlsStreamHost",
        "/configV3/initialCommon/defaultHlsStreamHost",
    ] {
        if let Some(host) = data.pointer(pointer).and_then(|v| v.as_str()) {
            push_host(&mut hosts, host);
        }
    }
    if let Some(map) = data
        .pointer("/configV3/initialCommon/hlsStreamHosts")
        .and_then(|v| v.as_object())
    {
        for value in map.values() {
            if let Some(host) = value.as_str() {
                push_host(&mut hosts, host);
            }
        }
    }
    hosts
}

/// True when the native resolver's error means the room cannot be watched
/// right now (private show or offline). Callers should surface the error as-is
/// instead of falling through to yt-dlp - whose extractor failure message
/// ("Unable to extract data") masks the real reason with confusing noise.
pub(crate) fn is_room_unavailable(err: &AppError) -> bool {
    let msg = err.to_string();
    msg.contains("private show") || msg.contains(" is offline")
}

/// Native (no yt-dlp) resolution of a Stripchat room HLS URL by parsing the
/// room page's `window.__PRELOADED_STATE__` blob.
///
/// Used both by the adapter's `resolve_stream_url` and by
/// `AppState::resolve_livestream_urls` (the live-player path), which would
/// otherwise go straight to yt-dlp - whose Stripchat extractor frequently
/// fails with "Unable to extract data".
pub(crate) async fn resolve_stream_url_native(ctx: &SiteContext, url: &str) -> AppResult<String> {
    let username = url
        .trim_end_matches('/')
        .split('/')
        .next_back()
        .unwrap_or("");
    if username.is_empty() || username.contains('?') || !is_valid_username(username) {
        return Err(AppError::Other("invalid stripchat username".to_string()));
    }

    // Rebuild from the trusted host + validated username so a crafted caller
    // URL cannot redirect this request to an arbitrary origin (SSRF).
    let room_url = format!("{BASE}/{username}");

    // Vault cookies travel with the room page (age gate / logged-in variants).
    // `fetch_html` also re-validates the outbound URL before the request.
    let html = ctx
        .fetch_with_headers(
            &room_url,
            "stripchat",
            Some(&[
                (
                    "Accept",
                    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                ),
                ("Accept-Language", "en-US,en;q=0.9"),
            ]),
        )
        .await
        .map_err(|e| {
            info!("[stripchat] native fetch failed for {username}: {e}");
            AppError::Other(format!("stripchat fetch failed: {e}"))
        })?;

    let state = parse_preloaded_state_html(&html, username).map_err(|e| {
        info!("[stripchat] native resolve failed for {username}: {e}");
        e
    })?;

    // Try hosts in order
    for host in &state.hosts {
        let m3u8 = format!(
            "https://edge-hls.{host}/hls/{}/master/{}_auto.m3u8",
            state.model_id, state.model_id
        );
        // Quick check if it's accessible
        if let Ok(r) = ctx.client.head(&m3u8).send().await {
            if r.status().is_success() || r.status().is_redirection() {
                info!("[stripchat] native resolve ok for {username} via {host}");
                return Ok(m3u8);
            }
        }
    }
    // If head checks fail, still return first one - hls.js might handle it
    info!(
        "[stripchat] native resolve ok for {username} (no HEAD check passed, using {})",
        state.hosts[0]
    );
    Ok(format!(
        "https://edge-hls.{}/hls/{}/master/{}_auto.m3u8",
        state.hosts[0], state.model_id, state.model_id
    ))
}

impl StripchatAdapter {
    async fn resolve_stream_url_native(&self, ctx: &SiteContext, url: &str) -> AppResult<String> {
        resolve_stream_url_native(ctx, url).await
    }

    async fn browse_listing(&self, ctx: &SiteContext, query: BrowseQuery) -> AppResult<BrowsePage> {
        let url = build_listing_url(&query);
        let api_url = build_api_url(&query);

        info!(
            "[stripchat] browse_listing: kind={:?}, slug={}, api_url={}",
            query.kind, query.slug, api_url
        );

        // Livestream listings come from the septaent models feed first: it
        // returns live public rooms with a direct 480p HLS URL and honors
        // `modelsCountry`. Search, tags, and a failed/empty feed fall through
        // to the official Stripchat API. No vault cookie is sent to septaent.
        if matches!(query.kind, BrowseKind::Livestream) {
            let septaent_url = build_septaent_url(&query);
            info!("[stripchat] septaent listing: {septaent_url}");
            if let Ok(body) = fetch_septaent_json(ctx, &septaent_url).await {
                if let Some(rooms) = parse_septaent_json(&body, query.filters.country.as_deref()) {
                    info!("[stripchat] septaent returned {} rooms", rooms.len());
                    return Ok(build_browse_page(rooms, query.page));
                }
            }
            // Official listings cannot honor `modelsCountry`. Returning them
            // would ignore the country the Live tab asked for.
            if septaent_country(query.filters.country.as_deref()).is_some() {
                return Err(AppError::Site(
                    "Stripchat country filter is unavailable right now.".into(),
                ));
            }
        }

        if let Ok(body) = ctx
            .fetch_json_api(&api_url, self.id(), &format!("{BASE}/"))
            .await
        {
            if let Some(rooms) = parse_api_json(&body) {
                info!("[stripchat] API returned {} rooms", rooms.len());
                return Ok(build_browse_page(rooms, query.page));
            }
        }

        if let Ok(html) = ctx.fetch_html(&url, self.id()).await {
            if let Some(rooms) = parse_listing_html(&html) {
                info!("[stripchat] HTML returned {} rooms", rooms.len());
                return Ok(build_browse_page(rooms, query.page));
            }
        }

        // Tertiary: webview bridge (desktop only).
        #[cfg(desktop)]
        if let Some(app) = ctx.app().app_handle() {
            let rooms =
                crate::sites::adapters::stripchat_webview::_fetch_listing(app, ctx._vault(), &url)
                    .await?;
            if !rooms.is_empty() {
                return Ok(build_webview_browse_page(rooms, query.page));
            }
        }

        // Nothing worked.
        Err(AppError::Site(
            "No rooms found from Stripchat — import cookies in Settings → Cookies or the listing page may have changed.".into(),
        ))
    }

    /// `model` kind: return a single synthetic `MediaItem` pointing at the model's room.
    async fn browse_model(&self, _ctx: &SiteContext, query: BrowseQuery) -> AppResult<BrowsePage> {
        let slug_raw = query.slug.trim();
        if slug_raw.is_empty() {
            return Ok(BrowsePage {
                items: vec![],
                page: query.page,
                has_more: false,
                total: None,
                ..Default::default()
            });
        }
        let (room_url, username) = if slug_raw.starts_with("http") {
            let u = extract_username_from_url(slug_raw).unwrap_or_default();
            (slug_raw.to_string(), u)
        } else {
            let u = path_slug(slug_raw);
            (format!("{BASE}/{u}/"), u)
        };
        if username.is_empty() {
            return Ok(BrowsePage {
                items: vec![],
                page: query.page,
                has_more: false,
                total: None,
                ..Default::default()
            });
        }
        Ok(BrowsePage {
            items: vec![MediaItem {
                id: Uuid::new_v4().to_string(),
                title: username.clone(),
                url: room_url,
                thumbnail: None,
                duration: None,
                site_id: "stripchat".to_string(),
                performers: vec![username.clone()],
                tags: vec![],
                description: None,
                channel: Some(username.clone()),
                is_live: Some(true),
                viewers: None,
                age: None,
                gender: None,
                stream_url: None,
                embed_url: Some(format!("{BASE}/embed/{username}/")),
                locked: None,
            }],
            page: query.page,
            has_more: false,
            total: Some(1),
            ..Default::default()
        })
    }
}

/// Room data parsed from API response or HTML.
struct HttpRoom {
    username: String,
    title: String,
    thumbnail: Option<String>,
    viewers: Option<u32>,
    age: Option<u32>,
    gender: Option<String>,
    stream_url: Option<String>,
    tags: Vec<String>,
}

fn room_to_item(room: &HttpRoom) -> MediaItem {
    let room_url = format!("{BASE}/{}/", room.username);
    let embed_url = format!("{BASE}/embed/{}/", room.username);
    let subject = crate::sites::listing::strip_html_tags(&room.title);
    let tags = crate::sites::listing::merge_room_tags(room.tags.clone(), &subject);
    MediaItem {
        id: Uuid::new_v4().to_string(),
        title: room.title.clone(),
        url: room_url,
        thumbnail: room.thumbnail.clone(),
        duration: None,
        site_id: "stripchat".to_string(),
        performers: vec![room.username.clone()],
        tags,
        description: (!subject.is_empty() && subject != room.username).then_some(subject),
        channel: Some(room.username.clone()),
        is_live: Some(true),
        viewers: room.viewers,
        age: room.age,
        gender: room.gender.clone(),
        stream_url: room.stream_url.clone(),
        embed_url: Some(embed_url),
        locked: None,
    }
}

fn build_browse_page(rooms: Vec<HttpRoom>, page: u32) -> BrowsePage {
    let items: Vec<MediaItem> = rooms.into_iter().map(|r| room_to_item(&r)).collect();
    let has_more = items.len() >= 30;
    BrowsePage {
        items,
        page,
        has_more,
        total: None,
        ..Default::default()
    }
}

#[cfg(desktop)]
fn build_webview_browse_page(
    rooms: Vec<crate::sites::adapters::stripchat_webview::_RawRoom>,
    page: u32,
) -> BrowsePage {
    let items: Vec<MediaItem> = rooms.iter().map(map_room).collect();
    let has_more = items.len() >= 30;
    BrowsePage {
        items,
        page,
        has_more,
        total: None,
        ..Default::default()
    }
}

fn build_api_url(query: &BrowseQuery) -> String {
    let offset = (query.page.saturating_sub(1)) * 48;
    match query.kind {
        BrowseKind::Tag => {
            let tag = path_slug(&query.slug);
            format!(
                "{BASE}/api/front/models?improveTs=false&removeShows=false&limit={MAX_ROOMS}&offset={offset}&primaryTag=girls&sortBy=stripRanking&filterGroupTags=%5B%5B%22{tag}%22%5D%5D"
            )
        }
        BrowseKind::Search => {
            let q = url_slug(&query.slug);
            format!(
                "{BASE}/api/front/v4/models/search/group/username?query={q}&limit={MAX_ROOMS}&offset={offset}&primaryTag=girls"
            )
        }
        _ => {
            let tag = septaent_tag(query.filters.tag.as_deref());
            format!(
                "{BASE}/api/front/models?improveTs=false&removeShows=false&limit={MAX_ROOMS}&offset={offset}&primaryTag={tag}&sortBy=stripRanking"
            )
        }
    }
}

fn build_listing_url(query: &BrowseQuery) -> String {
    match query.kind {
        BrowseKind::Livestream => {
            if query.slug.starts_with("http") {
                query.slug.clone()
            } else if query.slug.is_empty() {
                format!("{BASE}/")
            } else {
                format!("{}/{}/", BASE, path_slug(&query.slug))
            }
        }
        BrowseKind::Tag => format!("{BASE}/tags/{}/", path_slug(&query.slug)),
        BrowseKind::Search => format!("{BASE}/search?q={}", url_slug(&query.slug)),
        _ => {
            if query.slug.starts_with("http") {
                query.slug.clone()
            } else if query.slug.is_empty() {
                format!("{BASE}/")
            } else {
                format!("{}/{}/", BASE, path_slug(&query.slug))
            }
        }
    }
}

fn septaent_tag(filters_tag: Option<&str>) -> &'static str {
    match filters_tag
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("men") => "men",
        _ => "girls",
    }
}

/// Two ASCII letters only. Anything else is ignored so a crafted filter
/// cannot inject extra query parameters.
fn septaent_country(country: Option<&str>) -> Option<String> {
    let country = country?.trim().to_ascii_lowercase();
    if country.len() == 2 && country.bytes().all(|b| b.is_ascii_lowercase()) {
        Some(country)
    } else {
        None
    }
}

fn build_septaent_url(query: &BrowseQuery) -> String {
    let offset = query
        .page
        .saturating_sub(1)
        .saturating_mul(MAX_ROOMS as u32);
    let tag = septaent_tag(query.filters.tag.as_deref());
    let mut url = format!("{SEPTAENT_BASE}/api/models?tag={tag}&limit={MAX_ROOMS}&offset={offset}");
    if let Some(country) = septaent_country(query.filters.country.as_deref()) {
        url.push_str("&modelsCountry=");
        url.push_str(&country);
    }
    url
}

async fn fetch_septaent_json(ctx: &SiteContext, url: &str) -> AppResult<String> {
    let url = crate::sites::urls::validate_outbound_fetch_url(url)?;
    let resp = ctx
        .client
        .get(&url)
        .header("Accept", "application/json")
        .header("User-Agent", crate::sites::BROWSER_UA)
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
        .map_err(|e| AppError::Other(format!("septaent fetch failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "septaent fetch failed: {}",
            resp.status()
        )));
    }
    resp.text()
        .await
        .map_err(|e| AppError::Other(format!("septaent read failed: {e}")))
}

fn allowed_stream_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == "saawsedge.com"
        || host.ends_with(".saawsedge.com")
        || host == "doppiocdn.media"
        || host.ends_with(".doppiocdn.media")
        || host == "doppiocdn.com"
        || host.ends_with(".doppiocdn.com")
}

fn trusted_hls_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let parsed = url::Url::parse(raw).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?;
    if !allowed_stream_host(host) {
        return None;
    }
    if !parsed.path().contains(".m3u8") {
        return None;
    }
    Some(raw.to_string())
}

fn septaent_stream_url(model: &serde_json::Value) -> Option<String> {
    let stream = model.get("stream")?;
    let urls = stream.get("urls");
    let candidates = [
        urls.and_then(|u| u.get("480p")).and_then(|v| v.as_str()),
        stream.get("url").and_then(|v| v.as_str()),
        urls.and_then(|u| u.get("original"))
            .and_then(|v| v.as_str()),
    ];
    candidates.into_iter().flatten().find_map(trusted_hls_url)
}

/// Parse the septaent `/api/models` payload. Unknown fields are ignored.
/// Models whose status is present and not `public` are dropped, as are
/// models whose `modelsCountry` does not match an active country filter.
fn parse_septaent_json(body: &str, country: Option<&str>) -> Option<Vec<HttpRoom>> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let arr = v.get("models")?.as_array()?;
    if arr.is_empty() {
        return None;
    }
    let want_country = septaent_country(country);
    let rooms: Vec<HttpRoom> = arr
        .iter()
        .filter_map(|r| {
            let username = r.get("username")?.as_str()?.trim();
            if username.is_empty() || !is_valid_username(username) {
                return None;
            }
            if let Some(status) = r.get("status").and_then(|s| s.as_str()) {
                if !status.eq_ignore_ascii_case("public") {
                    return None;
                }
            }
            if let Some(want) = want_country.as_deref() {
                let got = r
                    .get("modelsCountry")
                    .and_then(|c| c.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if got != want {
                    return None;
                }
            }
            let thumbnail = r
                .get("previewUrlThumbSmall")
                .or_else(|| r.get("previewUrlThumbBig"))
                .or_else(|| r.get("previewUrl"))
                .or_else(|| r.get("avatarUrl"))
                .and_then(|t| t.as_str())
                .map(|s| s.to_string());
            let viewers = r
                .get("viewersCount")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let gender = r
                .get("gender")
                .or_else(|| r.get("broadcastGender"))
                .and_then(|g| g.as_str())
                .map(|s| s.to_string());
            Some(HttpRoom {
                username: username.to_string(),
                title: username.to_string(),
                thumbnail,
                viewers,
                age: None,
                gender,
                stream_url: septaent_stream_url(r),
                tags: vec![],
            })
        })
        .take(MAX_ROOMS)
        .collect();
    if rooms.is_empty() {
        None
    } else {
        Some(rooms)
    }
}

/// Try to parse a JSON API response for room data.
fn parse_api_json(body: &str) -> Option<Vec<HttpRoom>> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let rooms_val = v
        .get("rooms")
        .or_else(|| v.get("results"))
        .or_else(|| v.get("data"))
        .or_else(|| v.get("models"))
        .or_else(|| if v.is_array() { Some(&v) } else { None });
    let arr = rooms_val?.as_array()?;
    if arr.is_empty() {
        return None;
    }
    let rooms: Vec<HttpRoom> = arr
        .iter()
        .filter_map(|r| {
            let username = r.get("username")?.as_str()?;
            let title = crate::sites::urls::html_unescape(
                r.get("subject")
                    .or_else(|| r.get("title"))
                    .or_else(|| r.get("display_name"))
                    .or_else(|| r.get("room_subject"))
                    .and_then(|t| t.as_str())
                    .unwrap_or(username),
            )
            .trim()
            .to_string();
            let thumbnail = r
                .get("previewUrlThumbSmall")
                .or_else(|| r.get("previewUrlThumbBig"))
                .or_else(|| r.get("previewUrl"))
                .or_else(|| r.get("avatarUrl"))
                .or_else(|| r.get("img"))
                .or_else(|| r.get("thumbnailUrl"))
                .or_else(|| r.get("thumbnail"))
                .or_else(|| r.get("image_url"))
                .or_else(|| r.get("preview"))
                .and_then(|t| t.as_str())
                .map(|s| s.to_string());
            let viewers = r
                .get("viewersCount")
                .or_else(|| r.get("num_users"))
                .or_else(|| r.get("viewers"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let age = r.get("age").and_then(|a| a.as_u64()).map(|n| n as u32);
            let gender = r
                .get("gender")
                .or_else(|| r.get("genderGroup"))
                .and_then(|g| g.as_str())
                .map(|s| s.to_string());
            let stream_url = r
                .get("hlsPlaylist")
                .and_then(|t| t.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let tags = crate::sites::listing::parse_json_room_tags(r);
            Some(HttpRoom {
                username: username.to_string(),
                title: if title.is_empty() {
                    username.to_string()
                } else {
                    title
                },
                thumbnail,
                viewers,
                age,
                gender,
                stream_url,
                tags,
            })
        })
        .take(MAX_ROOMS)
        .collect();
    if rooms.is_empty() {
        None
    } else {
        Some(rooms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_api_json_reads_stripchat_models() {
        let body = r#"{
            "models": [{
                "username": "demo_model",
                "previewUrlThumbSmall": "https://example.com/thumb.jpg",
                "viewersCount": 42,
                "genderGroup": "F",
                "hlsPlaylist": "https://edge-hls.example/hls/1/master/1_240p.m3u8",
                "isLive": true
            }],
            "totalCount": 1
        }"#;
        let rooms = parse_api_json(body).expect("rooms");
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].username, "demo_model");
        assert_eq!(rooms[0].viewers, Some(42));
        assert!(rooms[0].stream_url.as_deref().unwrap().contains("m3u8"));
    }

    #[test]
    fn listing_maps_tags_and_subject() {
        let body = r#"{
            "models": [{
                "username": "demo_model",
                "subject": "Evening show #oil",
                "previewUrlThumbSmall": "https://example.com/thumb.jpg",
                "viewersCount": 42,
                "genderGroup": "C",
                "tags": ["oil", "couple"],
                "hlsPlaylist": "https://edge-hls.example/hls/1/master/1_240p.m3u8",
                "isLive": true
            }],
            "totalCount": 1
        }"#;
        let rooms = parse_api_json(body).expect("rooms");
        let item = room_to_item(&rooms[0]);
        assert_eq!(item.description.as_deref(), Some("Evening show #oil"));
        assert!(item.tags.iter().any(|t| t == "oil"));
        assert!(item.tags.iter().any(|t| t == "couple"));
    }

    #[test]
    fn parse_preloaded_state_html_extracts_model_and_hosts() {
        let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("stripchat_preloaded.html");
        let html = std::fs::read_to_string(&fixture_path).expect("stripchat fixture");
        let state = parse_preloaded_state_html(&html, "madelinexx").expect("state");
        assert_eq!(state.model_id, "168472333");
        assert!(!state.hosts.is_empty());
        assert!(state.hosts.iter().any(|h| h.contains("doppiocdn")));
    }

    #[test]
    fn parse_preloaded_state_html_accepts_numeric_id_and_group_show() {
        let html = r#"<!doctype html><html><body><script>window.__PRELOADED_STATE__={"viewCam":{"model":{"id":168472333,"isLive":true,"status":"groupShow"},"show":{"mode":"groupShow","endedAt":null}},"configV3":{"static":{"featureSettings":{"hlsFallback":{"fallbackDomains":["doppiocdn.media"]}}},"initialCommon":{"hlsStreamHost":"doppiocdn.media"}}};</script></body></html>"#;
        let state = parse_preloaded_state_html(html, "demo").expect("state");
        assert_eq!(state.model_id, "168472333");
        assert!(state.hosts.contains(&"doppiocdn.media".to_string()));
    }

    #[test]
    fn parse_preloaded_state_html_rejects_offline() {
        let html = r#"<!doctype html><html><body><script>window.__PRELOADED_STATE__={"viewCam":{"model":{"id":"123456","isLive":false},"show":null},"config":{"data":{"features":{"featuresV2":{"hlsFallback":{"fallbackDomains":["doppiocdn.net"]}}}}}};</script></body></html>"#;
        let err = parse_preloaded_state_html(html, "demo").unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("offline"));
    }

    #[test]
    fn parse_preloaded_state_html_rejects_private_show() {
        let html = r#"<!doctype html><html><body><script>window.__PRELOADED_STATE__={"viewCam":{"model":{"id":"123456","isLive":true,"status":"private"},"show":{"mode":"private","endedAt":null}},"config":{"data":{"features":{"featuresV2":{"hlsFallback":{"fallbackDomains":["doppiocdn.net"]}}}}}};</script></body></html>"#;
        let err = parse_preloaded_state_html(html, "demo").unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("private"));
        assert!(is_room_unavailable(&err));
    }

    #[test]
    fn parse_preloaded_state_html_ended_private_show_is_offline() {
        let html = r#"<!doctype html><html><body><script>window.__PRELOADED_STATE__={"viewCam":{"model":{"id":123456,"isLive":false,"status":"off"},"show":{"mode":"private","endedAt":"2026-12-30T22:47:15Z"}},"configV3":{"initialCommon":{"hlsStreamHost":"doppiocdn.media"}}};</script></body></html>"#;
        let err = parse_preloaded_state_html(html, "demo").unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("offline"));
    }

    #[test]
    fn parse_preloaded_state_html_ended_private_status_is_offline() {
        let html = r#"<!doctype html><html><body><script>window.__PRELOADED_STATE__={"viewCam":{"model":{"id":123456,"isLive":false,"status":"private"},"show":{"mode":"private","endedAt":"2026-12-30T22:47:15Z"}},"configV3":{"initialCommon":{"hlsStreamHost":"doppiocdn.media"}}};</script></body></html>"#;
        let err = parse_preloaded_state_html(html, "demo").unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("offline"));
        assert!(!msg.contains("private"));
    }

    fn septaent_query(page: u32, tag: Option<&str>, country: Option<&str>) -> BrowseQuery {
        BrowseQuery {
            kind: BrowseKind::Livestream,
            slug: String::new(),
            page,
            orientation: None,
            filters: crate::models::BrowseFilters {
                tag: tag.map(str::to_string),
                country: country.map(str::to_string),
                ..Default::default()
            },
        }
    }

    #[test]
    fn build_septaent_url_uses_tag_country_limit_and_offset() {
        let url = build_septaent_url(&septaent_query(2, Some("men"), Some("DE")));
        assert!(url.starts_with("https://go.septaent.com/api/models?"));
        assert!(url.contains("tag=men"));
        assert!(url.contains("limit=48"));
        assert!(url.contains("offset=48"));
        assert!(url.contains("modelsCountry=de"));
        assert!(!url.contains("DE"));

        let fallback = build_septaent_url(&septaent_query(1, Some("couples"), Some("deutschland")));
        assert!(fallback.contains("tag=girls"));
        assert!(!fallback.contains("modelsCountry"));
        assert!(fallback.contains("offset=0"));

        let huge = build_septaent_url(&septaent_query(u32::MAX, None, None));
        assert!(huge.contains(&format!("offset={}", u32::MAX)));
    }

    #[test]
    fn parse_septaent_json_prefers_480p_and_filters() {
        let body = r#"{
            "models": [
                {
                    "username": "demo_de",
                    "previewUrlThumbSmall": "https://example.com/thumb.jpg",
                    "viewersCount": 42,
                    "gender": "female",
                    "modelsCountry": "de",
                    "status": "public",
                    "stream": {
                        "url": "https://edge-hls.saawsedge.com/hls/1/master/1_240p.m3u8",
                        "urls": {
                            "480p": "https://edge-hls.saawsedge.com/hls/1/master/1_480p.m3u8",
                            "original": "https://edge-hls.saawsedge.com/hls/1/master/1_480p.m3u8"
                        }
                    }
                },
                {
                    "username": "demo_us",
                    "modelsCountry": "us",
                    "status": "public",
                    "stream": { "url": "https://edge-hls.saawsedge.com/hls/2/master/2_480p.m3u8" }
                },
                {
                    "username": "demo_private",
                    "modelsCountry": "de",
                    "status": "private",
                    "stream": { "url": "https://edge-hls.saawsedge.com/hls/3/master/3_480p.m3u8" }
                },
                {
                    "username": "demo_bad_host",
                    "modelsCountry": "de",
                    "status": "public",
                    "previewUrlThumbSmall": "https://example.com/bad.jpg",
                    "viewersCount": 7,
                    "stream": { "url": "https://evil.example/hls/4/master/4_480p.m3u8" }
                }
            ]
        }"#;
        let rooms = parse_septaent_json(body, Some("de")).expect("rooms");
        assert_eq!(rooms.len(), 2);
        assert_eq!(rooms[0].username, "demo_de");
        assert_eq!(rooms[0].viewers, Some(42));
        assert_eq!(
            rooms[0].thumbnail.as_deref(),
            Some("https://example.com/thumb.jpg")
        );
        assert_eq!(
            rooms[0].stream_url.as_deref(),
            Some("https://edge-hls.saawsedge.com/hls/1/master/1_480p.m3u8")
        );
        assert_eq!(rooms[1].username, "demo_bad_host");
        assert!(rooms[1].stream_url.is_none());
        let item = room_to_item(&rooms[0]);
        assert_eq!(item.stream_url, rooms[0].stream_url);
        assert_eq!(item.is_live, Some(true));
    }
}

/// Try to parse the HTML response as a list of room cards.
fn parse_listing_html(html: &str) -> Option<Vec<HttpRoom>> {
    use scraper::{Html, Selector};

    let document = Html::parse_document(html);

    // Multiple selector strategies for room cards.
    let link_selectors = [
        "a[href^='/']:not([href*='tags']):not([href*='search']):not([href*='embed']):not([href*='api']):not([href*='auth']):not([href*='login']):not([href*='register']):not([href*='about']):not([href*='terms']):not([href*='dmca']):not([href*='faq']):not([href*='pricing']):not([href*='blog']):not([href*='press'])",
        ".room-card a[href^='/']",
        "a.model-card[href^='/']",
        ".models-list a[href^='/']",
    ];

    let mut rooms: Vec<HttpRoom> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for sel_str in &link_selectors {
        let Ok(sel) = Selector::parse(sel_str) else {
            continue;
        };
        for el in document.select(&sel) {
            let href = el.value().attr("href").unwrap_or("");
            let username = href
                .trim_matches('/')
                .split('/')
                .next()
                .filter(|s| !s.is_empty() && !s.contains('?') && !s.contains('#'))?;

            // Filter out non-username paths.
            if !is_valid_username(username) {
                continue;
            }

            if !seen.insert(username.to_string()) {
                continue;
            }

            let title = crate::sites::urls::html_unescape(
                &el.value()
                    .attr("title")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| el.text().collect::<String>().trim().to_string()),
            )
            .replace('\n', " ")
            .trim()
            .to_string();

            if title.is_empty() || title.len() < 2 {
                continue;
            }

            // Extract thumbnail from nearby img elements.
            let thumbnail = find_thumbnail_near_element(&el);
            let viewers = extract_viewers_from_text(&title);
            let age = extract_age_from_text(&title);

            rooms.push(HttpRoom {
                username: username.to_string(),
                title,
                thumbnail,
                viewers,
                age,
                gender: None,
                stream_url: None,
                tags: vec![],
            });

            if rooms.len() >= MAX_ROOMS {
                break;
            }
        }
        if !rooms.is_empty() {
            break;
        }
    }

    if rooms.is_empty() {
        None
    } else {
        Some(rooms)
    }
}

fn find_thumbnail_near_element(element: &scraper::ElementRef<'_>) -> Option<String> {
    use scraper::Selector;

    // Try multiple thumbnail CDN domains used by Stripchat
    let img_selectors = [
        "img[src*='static.stripchat.com']",
        "img[data-src*='static.stripchat.com']",
        "img[src*='thumbs-strip']",
    ];

    for sel_str in &img_selectors {
        let Ok(sel) = Selector::parse(sel_str) else {
            continue;
        };
        if let Some(img) = element.select(&sel).next() {
            let src = img
                .value()
                .attr("src")
                .or_else(|| img.value().attr("data-src"))
                .filter(|s| !s.starts_with("data:"));
            if let Some(s) = src {
                return Some(normalize_thumb_url(s));
            }
        }
    }

    // Fallback: find any img that looks like a thumbnail within this element
    let any_img = Selector::parse("img").ok()?;
    element.select(&any_img).find_map(|img| {
        let src = img
            .value()
            .attr("src")
            .or_else(|| img.value().attr("data-src"))
            .filter(|s| !s.starts_with("data:") && s.len() > 10)?;
        Some(normalize_thumb_url(src))
    })
}

fn normalize_thumb_url(s: &str) -> String {
    if s.starts_with("//") {
        format!("https:{s}")
    } else if s.starts_with('/') {
        format!("https://static.stripchat.com{s}")
    } else if !s.starts_with("http") {
        format!("https://{BASE}{s}")
    } else {
        s.to_string()
    }
}

fn extract_viewers_from_text(text: &str) -> Option<u32> {
    for pattern in &["viewers", "watching", "people"] {
        if let Some(idx) = text.to_lowercase().find(pattern) {
            let before = &text[..idx];
            let num_str: String = before
                .chars()
                .rev()
                .take_while(|c| {
                    c.is_ascii_digit() || *c == '.' || *c == ',' || *c == 'k' || *c == 'K'
                })
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            if !num_str.is_empty() {
                if let Some(num) = parse_viewer_count(&num_str) {
                    return Some(num);
                }
            }
        }
    }
    None
}

fn parse_viewer_count(raw: &str) -> Option<u32> {
    let lower = raw.trim().to_lowercase();
    if let Some(num_str) = lower.strip_suffix('k') {
        if let Ok(num) = num_str.parse::<f64>() {
            return Some((num * 1000.0) as u32);
        }
    }
    lower.replace(',', "").parse::<u32>().ok()
}

fn extract_age_from_text(text: &str) -> Option<u32> {
    for word in text.split_whitespace() {
        if let Ok(age) = word.parse::<u32>() {
            if (18..=99).contains(&age) {
                return Some(age);
            }
        }
    }
    None
}

fn extract_username_from_url(url: &str) -> Option<String> {
    let path = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let path = path.split('?').next().unwrap_or(path);
    let after_host = path.split_once('/').map(|(_, rest)| rest).unwrap_or("");
    let first = after_host.split('/').find(|s| !s.is_empty())?;
    if first.is_empty() || !is_valid_username(first) {
        return None;
    }
    Some(first.to_string())
}

#[cfg(desktop)]
fn map_room(room: &crate::sites::adapters::stripchat_webview::_RawRoom) -> MediaItem {
    let username = &room.username;
    let room_url = format!("{BASE}/{username}/");
    let embed_url = format!("{BASE}/embed/{username}/");
    MediaItem {
        id: Uuid::new_v4().to_string(),
        title: room.title.clone(),
        url: room_url,
        thumbnail: room.thumbnail.clone(),
        duration: None,
        site_id: "stripchat".to_string(),
        performers: vec![username.clone()],
        tags: vec![],
        description: None,
        channel: Some(username.clone()),
        is_live: Some(true),
        viewers: room.viewers,
        age: room.age,
        gender: room.gender.clone(),
        stream_url: None,
        embed_url: Some(embed_url),
        locked: None,
    }
}

fn path_slug(slug: &str) -> String {
    slug.trim_start_matches('/')
        .trim_end_matches('/')
        .replace(' ', "_")
}

fn url_slug(slug: &str) -> String {
    slug.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                String::from(b as char)
            }
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
