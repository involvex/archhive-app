use crate::error::{AppError, AppResult};
use crate::models::{
    BrowseKind, BrowseOrientation, BrowsePage, BrowseQuery, DownloadPlan, DownloadTool, MediaItem,
};
use crate::sites::{SiteAdapter, SiteContext};
use async_trait::async_trait;
use tracing::info;
use uuid::Uuid;

const BASE: &str = "https://chaturbate.com";

pub struct ChaturbateAdapter;

#[async_trait]
impl SiteAdapter for ChaturbateAdapter {
    fn id(&self) -> &str {
        "chaturbate"
    }

    fn display_name(&self) -> &str {
        "Chaturbate"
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

    fn browse_options(&self) -> crate::models::BrowseOptions {
        crate::models::BrowseOptions {
            has_categories: true,
            ..Default::default()
        }
    }

    /// Currently popular room hashtags (JSON `{"all_tags": [...]}`).
    async fn list_categories(
        &self,
        ctx: &SiteContext,
    ) -> AppResult<Vec<crate::models::SiteCategory>> {
        let body = ctx
            .fetch_json_api(
                &format!("{BASE}/api/ts/hashtags/top_tags/?count=120"),
                self.id(),
                &format!("{BASE}/"),
            )
            .await?;
        Ok(parse_top_tags(&body))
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
        // Native edge-HLS lookup first: mmcdn fingerprint-checks TLS, so
        // yt-dlp (and plain reqwest) get 403 on the playlist even with the
        // right UA/Referer. An offline/private verdict is final.
        match resolve_stream_url_native(ctx, url).await {
            Ok(master) => return Ok(master),
            Err(e) if is_room_unavailable(&e) => return Err(e),
            Err(e) => {
                info!("[chaturbate] native resolve failed, trying yt-dlp: {e}");
            }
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
            output_template: "chaturbate/%(uploader)s/%(title)s.%(ext)s".to_string(),
            tool: DownloadTool::YtDlp,
            title: Some(item.title.clone()),
            performers: item.performers.clone(),
            tags: item.tags.clone(),
            adapter_id: "chaturbate".to_string(),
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

impl ChaturbateAdapter {
    async fn browse_listing(&self, ctx: &SiteContext, query: BrowseQuery) -> AppResult<BrowsePage> {
        let url = build_listing_url(&query);
        let api_url = build_api_url(&query);

        // Debug logging
        info!(
            "[chaturbate] browse_listing: kind={:?}, slug={}, api_url={}",
            query.kind, query.slug, api_url
        );

        // Primary: JSON API (works on mobile; HTML is often placeholder-only cards).
        if let Ok(body) = ctx
            .fetch_json_api(&api_url, self.id(), &format!("{BASE}/"))
            .await
        {
            if let Some(rooms) = parse_api_json(&body) {
                info!("[chaturbate] API returned {} rooms", rooms.len());
                return Ok(api_rooms_to_page(rooms, query.page));
            }
        }

        // Secondary: HTML scraping (legacy server-rendered listings).
        if let Ok(html) = ctx.fetch_html(&url, self.id()).await {
            if let Some(rooms) = parse_listing_html(&html) {
                info!("[chaturbate] HTML returned {} rooms", rooms.len());
                return Ok(api_rooms_to_page(rooms, query.page));
            }
        }

        // Tertiary: webview bridge (desktop only).
        #[cfg(desktop)]
        if let Some(app) = ctx.app().app_handle() {
            let rooms =
                crate::sites::adapters::chaturbate_webview::_fetch_listing(app, ctx._vault(), &url)
                    .await?;
            if !rooms.is_empty() {
                let items: Vec<MediaItem> = rooms.into_iter().map(_map_room).collect();
                let has_more = items.len() >= 30;
                return Ok(BrowsePage {
                    items,
                    page: query.page,
                    has_more,
                    total: None,
                    ..Default::default()
                });
            }
        }

        // Nothing worked.
        Err(AppError::Site(
            "No rooms found from Chaturbate — import cookies in Settings → Cookies or the listing page may have changed.".into(),
        ))
    }

    /// `model` kind: return a single synthetic `MediaItem` pointing at the model's room.
    /// `resolve_livestream` (yt-dlp `--get-url`) is what actually resolves the stream URL
    /// when the user opens the player page — this listing entry is just a navigation card.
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
                site_id: "chaturbate".to_string(),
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

/// Room slugs that are site sections, never performers.
const RESERVED_CB_USERNAMES: &[&str] = &[
    "api",
    "tags",
    "search",
    "embed",
    "auth",
    "login",
    "register",
    "about",
    "terms",
    "dmca",
    "faq",
    "pricing",
    "blog",
    "press",
    "fullvideo",
];

fn is_valid_cb_username(username: &str) -> bool {
    if username.len() < 2 || username.len() > 64 {
        return false;
    }
    if RESERVED_CB_USERNAMES.contains(&username) {
        return false;
    }
    username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// True when the native resolver's verdict means the room cannot be watched
/// right now (offline/private/away/password/hidden). Callers surface it
/// as-is instead of falling through to yt-dlp, whose failure message would
/// mask the real reason (same pattern as Stripchat `is_room_unavailable`).
pub(crate) fn is_room_unavailable(err: &AppError) -> bool {
    let msg = err.to_string();
    msg.contains("private show")
        || msg.contains(" is offline")
        || msg.contains("Room is currently offline")
        || msg.contains("currently away")
        || msg.contains("password protected")
        || msg.contains("hidden session")
}

/// Shared browser-impersonating client for the edge lookup. mmcdn rejects
/// plain reqwest/yt-dlp TLS fingerprints with 403 ("w3: Forbidden") even
/// when UA + Referer are correct, so the AJAX call and (via the loopback
/// proxy) playlist fetches must present a Chrome JA3/JA4 profile.
pub(crate) fn impersonating_client() -> AppResult<&'static wreq::Client> {
    static CLIENT: std::sync::OnceLock<wreq::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let client = wreq::Client::builder()
        .emulation(wreq_util::Emulation::Chrome137)
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| AppError::Other(format!("chaturbate client build failed: {e}")))?;
    Ok(CLIENT.get_or_init(|| client))
}

/// Native (no yt-dlp) resolution of a Chaturbate room's edge HLS URL via
/// `POST /get_edge_hls_url_ajax/`, mirroring yt-dlp's Chaturbate extractor.
/// The returned URL is a muxed master playlist (video renditions plus an
/// EXT-X-MEDIA audio rendition), so it plays in a single `<video>` element
/// with `audio_url = None` — unlike the split chunklists yt-dlp surfaces.
///
/// Used by the adapter's `resolve_stream_url` and by
/// `AppState::resolve_livestream_urls` (the live-player path). The edge CDN
/// fingerprint-checks TLS, so this goes through a `wreq` Chrome-emulating
/// client; segment delivery still flows through the loopback media proxy,
/// which replays the same profile per request.
pub(crate) async fn resolve_livestream_urls_native(
    ctx: &SiteContext,
    url: &str,
) -> AppResult<(String, Option<String>)> {
    let username = extract_username_from_url(url).unwrap_or_default();
    if !is_valid_cb_username(&username) {
        return Err(AppError::Other("invalid chaturbate username".to_string()));
    }
    let room_url = format!("{BASE}/{username}/");
    let client = impersonating_client()?;

    let mut req = client
        .post(format!("{BASE}/get_edge_hls_url_ajax/"))
        .header(wreq::header::USER_AGENT, crate::sites::BROWSER_UA)
        .header(wreq::header::ACCEPT, "application/json")
        .header(wreq::header::REFERER, &room_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .form(&[("room_slug", username.as_str())]);
    if let Some(cookie) = ctx
        ._vault()
        .cookie_header_for_host("chaturbate", "chaturbate.com")
        .ok()
        .flatten()
        .filter(|h| !h.is_empty())
    {
        req = req.header(wreq::header::COOKIE, cookie);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| AppError::Other(format!("chaturbate edge ajax failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "chaturbate edge ajax failed: {}",
            resp.status()
        )));
    }
    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| AppError::Other(format!("chaturbate edge ajax parse failed: {e}")))?;

    let status = body
        .get("room_status")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match status {
        "public" => {}
        "offline" => return Err(AppError::Other(format!("{username} is offline"))),
        "private" => return Err(AppError::Other(format!("{username} is in a private show"))),
        "away" => return Err(AppError::Other(format!("{username} is currently away"))),
        "password protected" => {
            return Err(AppError::Other(format!(
                "{username} room is password protected"
            )))
        }
        "hidden" => {
            return Err(AppError::Other(format!(
                "{username} has a hidden session in progress"
            )))
        }
        other => {
            return Err(AppError::Other(format!(
                "chaturbate room_status {other:?} for {username}"
            )))
        }
    }

    let edge_url = body
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|u| u.starts_with("https://") && u.contains(".mmcdn.com/"))
        .ok_or_else(|| AppError::Other(format!("chaturbate edge url missing for {username}")))?;
    info!("[chaturbate] native resolve ok for {username}");
    Ok((edge_url.to_string(), None))
}

/// Single-URL convenience wrapper (muxed master; see
/// [`resolve_livestream_urls_native`]).
pub(crate) async fn resolve_stream_url_native(ctx: &SiteContext, url: &str) -> AppResult<String> {
    Ok(resolve_livestream_urls_native(ctx, url).await?.0)
}

/// Native edge HLS first; yt-dlp only on parse misses. Offline/private/away
/// verdicts stay final so callers do not hide them behind a 403.
pub(crate) async fn resolve_livestream_urls_with_fallback(
    ctx: &SiteContext,
    url: &str,
) -> AppResult<(String, Option<String>)> {
    match resolve_livestream_urls_native(ctx, url).await {
        Ok(pair) => Ok(pair),
        Err(e) if is_room_unavailable(&e) => Err(e),
        Err(e) => {
            info!("[chaturbate] native resolve failed, trying yt-dlp: {e}");
            crate::sites::urls::resolve_cam_stream_urls(ctx, "chaturbate", url).await
        }
    }
}

/// Single-URL cascade used by aggregator adapters (`resolve_stream_url`).
pub(crate) async fn resolve_stream_url_with_fallback(
    ctx: &SiteContext,
    url: &str,
) -> AppResult<String> {
    Ok(resolve_livestream_urls_with_fallback(ctx, url).await?.0)
}

/// Room data parsed from server-rendered HTML or API response.
struct HttpRoom {
    username: String,
    title: String,
    thumbnail: Option<String>,
    viewers: Option<u32>,
    age: Option<u32>,
    gender: Option<String>,
    tags: Vec<String>,
}

fn parse_top_tags(body: &str) -> Vec<crate::models::SiteCategory> {
    let json: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    json.get("all_tags")
        .or_else(|| json.get("tags"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    t.as_str()
                        .or_else(|| t.get("name").and_then(|n| n.as_str()))
                        .or_else(|| t.get("hashtag").and_then(|n| n.as_str()))
                })
                .filter(|t| !t.is_empty())
                .map(|t| crate::models::SiteCategory {
                    name: format!("#{t}"),
                    slug: t.to_string(),
                    kind: BrowseKind::Tag,
                    thumbnail: None,
                    count: None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn http_room_to_item(room: &HttpRoom) -> MediaItem {
    let room_url = format!("{BASE}/{}/", room.username);
    let embed_url = format!("{BASE}/embed/{}/", room.username);
    // Room subjects embed `<a href="/tag/x/">#x</a>` markup; show the
    // username as the card title (like Stripchat) and keep the cleaned
    // subject as the description.
    let subject = crate::sites::listing::strip_html_tags(&room.title);
    let tags = crate::sites::listing::merge_room_tags(room.tags.clone(), &subject);
    MediaItem {
        id: Uuid::new_v4().to_string(),
        title: room.username.clone(),
        url: room_url,
        thumbnail: room.thumbnail.clone(),
        duration: None,
        site_id: "chaturbate".to_string(),
        performers: vec![room.username.clone()],
        tags,
        description: (!subject.is_empty() && subject != room.username).then_some(subject),
        channel: Some(room.username.clone()),
        is_live: Some(true),
        viewers: room.viewers,
        age: room.age,
        gender: room.gender.clone(),
        stream_url: None,
        embed_url: Some(embed_url),
        locked: None,
    }
}

fn orient_to_chaturbate(o: BrowseOrientation) -> &'static str {
    match o {
        BrowseOrientation::Straight => "straight",
        BrowseOrientation::Gay => "gay",
        BrowseOrientation::Lesbian => "lesbian",
        BrowseOrientation::Transgender => "transgender",
    }
}

fn build_api_url(query: &BrowseQuery) -> String {
    let offset = (query.page.saturating_sub(1)) * 90;
    let mut url = match query.kind {
        BrowseKind::Tag => format!(
            "{BASE}/api/ts/roomlist/room-list/?enable_recommendations=false&limit=90&tag={}",
            path_slug(&query.slug)
        ),
        BrowseKind::Search => format!(
            "{BASE}/api/ts/roomlist/room-list/?enable_recommendations=false&limit=90&q={}",
            url_slug(&query.slug)
        ),
        BrowseKind::Livestream => {
            let mut u =
                format!("{BASE}/api/ts/roomlist/room-list/?enable_recommendations=false&limit=90");
            if !query.slug.is_empty() {
                u.push_str(&format!("&q={}", url_slug(&query.slug)));
            }
            u
        }
        _ => format!("{BASE}/api/ts/roomlist/room-list/?enable_recommendations=false&limit=90"),
    };
    if let Some(orient) = &query.orientation {
        if matches!(
            query.kind,
            BrowseKind::Livestream | BrowseKind::Tag | BrowseKind::Search
        ) {
            url.push_str(&format!("&orientation={}", orient_to_chaturbate(*orient)));
        }
    }
    if offset > 0 {
        url.push_str(&format!("&offset={offset}"));
    }
    url
}

fn api_rooms_to_page(rooms: Vec<HttpRoom>, page: u32) -> BrowsePage {
    let items: Vec<MediaItem> = rooms.iter().map(http_room_to_item).collect();
    let has_more = items.len() >= 30;
    BrowsePage {
        items,
        page,
        has_more,
        total: None,
        ..Default::default()
    }
}

/// Try to parse the HTML response as a list of room cards.
/// Handles both server-rendered full cards and placeholder-placeholder markup.
fn parse_listing_html(html: &str) -> Option<Vec<HttpRoom>> {
    use scraper::{Html, Selector};

    let document = Html::parse_document(html);

    // Try multiple selector strategies for room cards.
    let link_selectors = [
        // Direct room links: <a href="/username/"> inside room cards
        "li.roomCard a[href^='/']:not([href*='tags']):not([href*='search']):not([href*='embed'])",
        "a.roomCard__title[href^='/']",
        // Generic room links
        ".room_list_room a[href^='/']",
        "a[data-room][href^='/']",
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
            if username.len() < 2
                || username.contains('.')
                || username == "api"
                || username == "tags"
                || username == "search"
                || username == "embed"
                || username == "affiliates"
                || username == "auth"
            {
                continue;
            }

            if !seen.insert(username.to_string()) {
                continue;
            }

            let title = crate::sites::urls::html_unescape(
                el.value()
                    .attr("title")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| el.text().collect::<String>().trim().to_string())
                    .trim(),
            )
            .replace('\n', " ")
            .trim()
            .to_string();

            if title.is_empty() || title.len() < 2 {
                continue;
            }

            // Extract thumbnail from parent/ancestor img elements.
            let thumbnail = find_thumbnail_in_ancestors(&document);
            let viewers = extract_viewers_from_text(&title);
            let age = extract_age_from_text(&title);

            rooms.push(HttpRoom {
                username: username.to_string(),
                title,
                thumbnail,
                viewers,
                age,
                gender: None,
                tags: vec![],
            });

            if rooms.len() >= 48 {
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

fn find_thumbnail_in_ancestors(document: &scraper::Html) -> Option<String> {
    use scraper::Selector;
    let img_sel = Selector::parse(
        "img[src*='mmcdn.com'], img[data-src*='mmcdn.com'], img[src*='highwebmedia.com']",
    )
    .ok()?;
    document.select(&img_sel).find_map(|img| {
        img.value()
            .attr("src")
            .or_else(|| img.value().attr("data-src"))
            .filter(|s| !s.starts_with("data:"))
            .map(|s| {
                if s.starts_with("//") {
                    format!("https:{s}")
                } else if s.starts_with('/') {
                    format!("https://static.mmcdn.com{s}")
                } else if !s.starts_with("http") {
                    format!("https://{BASE}{s}")
                } else {
                    s.to_string()
                }
            })
    })
}

fn extract_viewers_from_text(text: &str) -> Option<u32> {
    // Patterns: "1.2k viewers", "500 watching", "120 viewers"
    for pattern in &["viewers", "watching"] {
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

/// Try to parse a JSON API response for room data.
fn parse_api_json(body: &str) -> Option<Vec<HttpRoom>> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let rooms_val = v
        .get("rooms")
        .or_else(|| v.get("results"))
        .or_else(|| v.get("data"))
        .or_else(|| v.as_array().map(|_| &v));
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
                    .or_else(|| r.get("room_subject"))
                    .and_then(|t| t.as_str())
                    .unwrap_or(username),
            )
            .trim()
            .to_string();
            let thumbnail = r
                .get("img")
                .or_else(|| r.get("thumbnail"))
                .or_else(|| r.get("image_url"))
                .and_then(|t| t.as_str())
                .map(|s| s.to_string());
            let viewers = r
                .get("num_users")
                .or_else(|| r.get("viewers"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let age = r
                .get("display_age")
                .or_else(|| r.get("age"))
                .and_then(|a| a.as_u64())
                .map(|n| n as u32);
            let gender = r
                .get("gender")
                .and_then(|g| g.as_str())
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
                tags,
            })
        })
        .take(48)
        .collect();
    if rooms.is_empty() {
        None
    } else {
        Some(rooms)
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
        BrowseKind::Search => format!("{BASE}/search/?q={}", url_slug(&query.slug)),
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

fn extract_username_from_url(url: &str) -> Option<String> {
    // Accept https://chaturbate.com/<user>/ or trailing path junk; return the first
    // path segment that looks like a username.
    let path = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let path = path.split('?').next().unwrap_or(path);
    let after_host = path.split_once('/').map(|(_, rest)| rest).unwrap_or("");
    let first = after_host.split('/').find(|s| !s.is_empty())?;
    if first.is_empty() || first == "tags" || first == "search" || first == "embed" {
        return None;
    }
    Some(first.to_string())
}

fn _map_room(room: crate::sites::adapters::chaturbate_webview::_RawRoom) -> MediaItem {
    let username = room.username;
    let room_url = format!("{BASE}/{username}/");
    let embed_url = format!("{BASE}/embed/{username}/");
    MediaItem {
        id: Uuid::new_v4().to_string(),
        title: room.title,
        url: room_url,
        thumbnail: room.thumbnail,
        duration: None,
        site_id: "chaturbate".to_string(),
        performers: vec![username.clone()],
        tags: vec![],
        description: None,
        channel: Some(username.clone()),
        is_live: Some(true),
        viewers: room.viewers,
        age: room.age,
        gender: room.gender,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cb_username_validation_rejects_reserved_and_paths() {
        assert!(is_valid_cb_username("molly_smith65"));
        assert!(is_valid_cb_username("some-user.1"));
        assert!(!is_valid_cb_username(""));
        assert!(!is_valid_cb_username("a"));
        assert!(!is_valid_cb_username("tags"));
        assert!(!is_valid_cb_username("fullvideo"));
        assert!(!is_valid_cb_username("../etc"));
        assert!(!is_valid_cb_username("two words"));
    }

    #[test]
    fn cb_room_unavailable_classifies_native_verdicts() {
        let offline = AppError::Other("maymay_way is offline".to_string());
        let private = AppError::Other("lilyjhones is in a private show".to_string());
        let away = AppError::Other("someone is currently away".to_string());
        let parse_miss = AppError::Other("chaturbate room_status \"weird\" for x".to_string());
        assert!(is_room_unavailable(&offline));
        assert!(is_room_unavailable(&private));
        assert!(is_room_unavailable(&away));
        assert!(!is_room_unavailable(&parse_miss));
    }

    #[test]
    fn cb_extract_username_from_room_urls() {
        assert_eq!(
            extract_username_from_url("https://chaturbate.com/molly_smith65/").as_deref(),
            Some("molly_smith65")
        );
        assert_eq!(
            extract_username_from_url("https://chaturbate.com/molly_smith65/?foo=1").as_deref(),
            Some("molly_smith65")
        );
        assert_eq!(
            extract_username_from_url("https://chaturbate.com/tags/x/"),
            None
        );
        assert_eq!(
            extract_username_from_url("https://chaturbate.com/embed/x/"),
            None
        );
    }

    #[test]
    fn parses_top_tags() {
        let tags = parse_top_tags(r#"{"all_tags":["18","ebony",""]}"#);
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[1].slug, "ebony");
        assert_eq!(tags[1].name, "#ebony");
    }

    #[test]
    fn parse_api_json_reads_chaturbate_ts_fields() {
        let body = r#"{
            "rooms": [{
                "username": "testuser",
                "subject": "Room title",
                "img": "https://thumb.live.mmcdn.com/riw/testuser.jpg",
                "num_users": 100,
                "display_age": 22,
                "gender": "f"
            }]
        }"#;
        let rooms = parse_api_json(body).expect("rooms");
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].username, "testuser");
        assert_eq!(rooms[0].title, "Room title");
        assert_eq!(
            rooms[0].thumbnail.as_deref(),
            Some("https://thumb.live.mmcdn.com/riw/testuser.jpg")
        );
        assert_eq!(rooms[0].viewers, Some(100));
        assert_eq!(rooms[0].age, Some(22));
    }

    #[test]
    fn listing_maps_tags_and_subject() {
        let body = r#"{
            "rooms": [{
                "username": "testuser",
                "subject": "Fun show #latina #new",
                "img": "https://thumb.live.mmcdn.com/riw/testuser.jpg",
                "num_users": 100,
                "display_age": 22,
                "gender": "f",
                "tags": ["latina", "18"]
            }]
        }"#;
        let rooms = parse_api_json(body).expect("rooms");
        let item = http_room_to_item(&rooms[0]);
        assert_eq!(item.description.as_deref(), Some("Fun show #latina #new"));
        assert!(item.tags.iter().any(|t| t == "latina"));
        assert!(item.tags.iter().any(|t| t == "18"));
        assert!(item.tags.iter().any(|t| t == "new"));
    }

    #[test]
    fn listing_extracts_hashtags_when_tags_array_missing() {
        let body = r#"{
            "rooms": [{
                "username": "testuser",
                "subject": "Come play #lovense",
                "gender": "c"
            }]
        }"#;
        let rooms = parse_api_json(body).expect("rooms");
        let item = http_room_to_item(&rooms[0]);
        assert_eq!(item.tags, vec!["lovense"]);
        assert_eq!(item.description.as_deref(), Some("Come play #lovense"));
    }
}
