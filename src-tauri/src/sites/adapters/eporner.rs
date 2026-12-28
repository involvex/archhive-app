use crate::error::{AppError, AppResult};
use crate::models::{
    BrowseKind, BrowseOptions, BrowseOrientation, BrowsePage, BrowseQuery, DownloadPlan,
    DownloadTool, FilterOption, MediaItem, SiteCategory,
};
use crate::sites::urls::{path_slug, query_slug};
use crate::sites::{SiteAdapter, SiteContext};
use async_trait::async_trait;
use tracing::info;
use uuid::Uuid;

const BASE: &str = "https://www.eporner.com";
const API_SEARCH: &str = "https://www.eporner.com/api/v2/video/search/";

pub struct EpornerAdapter;

#[async_trait]
impl SiteAdapter for EpornerAdapter {
    fn id(&self) -> &str {
        "eporner"
    }

    fn display_name(&self) -> &str {
        "Eporner"
    }

    fn base_url(&self) -> &str {
        BASE
    }

    fn supported_kinds(&self) -> Vec<BrowseKind> {
        vec![
            BrowseKind::Search,
            BrowseKind::Tag,
            BrowseKind::Category,
            BrowseKind::Video,
        ]
    }

    fn requires_cookies(&self) -> bool {
        false
    }

    fn browse_options(&self) -> BrowseOptions {
        eporner_options()
    }

    async fn list_categories(&self, ctx: &SiteContext) -> AppResult<Vec<SiteCategory>> {
        use crate::sites::listing::{parse_category_index, segment_after, CategorySpec};
        let html = ctx.fetch_html(&format!("{BASE}/cats/"), self.id()).await?;
        let slug = |href: &str| segment_after(href, "/cat/").filter(|s| s != "all");
        Ok(parse_category_index(
            &html,
            &CategorySpec {
                base: BASE,
                anchor_selector: "a[href^='/cat/'][title]",
                slug_from_href: &slug,
                kind: BrowseKind::Category,
                max: crate::sites::adapters::pornhub::ALL_CATEGORIES,
            },
        ))
    }

    /// "tags" = the top 500 tags on /cats/; a…z = /cats/<L>/ (500 each).
    async fn list_category_group(
        &self,
        ctx: &SiteContext,
        group: &str,
    ) -> AppResult<Vec<SiteCategory>> {
        if !eporner_tag_groups().iter().any(|g| g.id == group) {
            return Ok(Vec::new());
        }
        let url = if group == "tags" {
            format!("{BASE}/cats/")
        } else {
            format!("{BASE}/cats/{}/", group.to_ascii_uppercase())
        };
        let html = ctx.fetch_html(&url, self.id()).await?;
        Ok(parse_tag_index(&html))
    }

    async fn browse(&self, ctx: &SiteContext, query: BrowseQuery) -> AppResult<BrowsePage> {
        // Video kind: return a single MediaItem pointing at the video page.
        // yt-dlp handles URL resolution in resolve_stream_url; this listing
        // entry is just a navigation card.
        if query.kind == BrowseKind::Video {
            let video_url = if query.slug.starts_with("http") {
                query.slug.clone()
            } else {
                format!("{BASE}/video-{}/", query.slug)
            };
            return Ok(BrowsePage {
                items: vec![MediaItem {
                    id: video_url.clone(),
                    title: query.slug.clone(),
                    url: video_url,
                    thumbnail: None,
                    duration: None,
                    site_id: self.id().to_string(),
                    performers: vec![],
                    tags: vec![],
                    description: None,
                    channel: None,
                    is_live: None,
                    viewers: None,
                    age: None,
                    gender: None,
                    stream_url: None,
                    embed_url: None,
                    locked: None,
                }],
                page: query.page,
                has_more: false,
                total: Some(1),
                ..Default::default()
            });
        }

        // Category include/exclude only exists on the HTML listing pages
        // (/tag/<q>/[<page>/][<sort>/]?include=a,b&exclude=c), not the API.
        // Tags (/tag/<slug>/, case-sensitive slugs such as czech-ouQ9EM84)
        // are browsed on their exact tag page; include/exclude needs the
        // HTML listing too (the API has neither).
        let exact_tag = query.kind == BrowseKind::Tag && !query.slug.contains(',');
        if exact_tag || query.filters.include.is_some() || query.filters.exclude.is_some() {
            let url = build_filtered_html_url(&query);
            info!("[eporner] browse (include/exclude): {url}");
            let html = ctx.fetch_html(&url, self.id()).await?;
            let items = parse_listing_html(&html, self.id());
            let has_more = items.len() >= 30;
            return Ok(BrowsePage {
                items,
                page: query.page,
                has_more,
                total: None,
                ..Default::default()
            });
        }

        let api_url = build_api_url(&query);

        info!(
            "[eporner] browse: kind={:?}, slug={}, api_url={}",
            query.kind, query.slug, api_url
        );

        let body = ctx
            .fetch_with_headers(
                &api_url,
                self.id(),
                Some(&[("Accept", "application/json"), ("Referer", BASE)]),
            )
            .await?;

        let page = parse_api_json(&body, query.page, self.id())
            .ok_or_else(|| AppError::Site("No videos returned from Eporner API".to_string()))?;

        Ok(page)
    }

    async fn resolve_stream_url(&self, ctx: &SiteContext, url: &str) -> AppResult<String> {
        let runner = crate::sites::yt_dlp::SidecarRunner::new(ctx.app().clone());
        let cookies = ctx.cookie_file_for_site(self.id());
        let mut args = vec![
            url.to_string(),
            "--get-url".to_string(),
            "--no-warnings".to_string(),
            "--no-playlist".to_string(),
        ];
        if let Some(cookies) = cookies.as_ref() {
            args.push("--cookies".to_string());
            args.push(cookies.to_string_lossy().to_string());
        }
        let raw = runner.run_capture_for_stream_url("yt-dlp", &args).await?;
        let stream_url = raw
            .lines()
            .map(str::trim)
            .find(|line| {
                !line.is_empty() && (line.starts_with("http://") || line.starts_with("https://"))
            })
            .ok_or_else(|| AppError::Other("No stream URL resolved from Eporner".to_string()))?
            .to_string();
        // Eporner's CDN answers a foreign Referer (the WebView sends
        // http://tauri.localhost/) with a placeholder clip ("only available
        // on eporner.com", static.eporner.com/na.mp4). Play through the
        // loopback proxy, which sends Eporner's own Referer.
        Ok(super::pornhub::maybe_loopback_proxy(
            ctx,
            &stream_url,
            "https://www.eporner.com/",
        ))
    }

    async fn resolve_download(
        &self,
        _ctx: &SiteContext,
        item: &MediaItem,
    ) -> AppResult<DownloadPlan> {
        Ok(DownloadPlan {
            url: item.url.clone(),
            output_template: "%(uploader)s/%(title)s.%(ext)s".to_string(),
            tool: DownloadTool::YtDlp,
            title: Some(item.title.clone()),
            performers: item.performers.clone(),
            tags: item.tags.clone(),
            adapter_id: self.id().to_string(),
            thumbnail_url: item.thumbnail.clone(),
            duration: item.duration,
            channel: None,
            referer: Some(BASE.to_string()),
            initial_status: None,
            audio_url: None,
            max_duration_secs: None,
        })
    }
}

/// Map BrowseOrientation to Eporner's `gay` parameter.
/// - Straight → gay=0 (no gay content)
/// - Gay → gay=2 (only gay content)
/// - Lesbian/Transgender → gay=1 (include gay content, since Eporner doesn't distinguish)
fn orient_to_eporner_gay(o: BrowseOrientation) -> &'static str {
    match o {
        BrowseOrientation::Straight => "0",
        BrowseOrientation::Gay => "2",
        BrowseOrientation::Lesbian | BrowseOrientation::Transgender => "1",
    }
}

/// Extract a category name from an Eporner category URL.
/// e.g. `https://www.eporner.com/cat/japanese/` → `japanese`
/// e.g. `https://www.eporner.com/cat/4k-porn/` → `4k-porn`
/// Returns `None` if the URL is not a `/cat/<name>/` path.
fn extract_category_from_url(url: &str) -> Option<String> {
    if !url.starts_with("http") {
        return None;
    }
    let u = url.parse::<url::Url>().ok()?;
    let segs: Vec<&str> = u.path_segments()?.collect();
    // Find "cat" in path segments, then take the next one.
    let idx = segs.iter().position(|s| *s == "cat")?;
    let cat = segs.get(idx + 1)?.trim_matches('/');
    if cat.is_empty() {
        None
    } else {
        Some(cat.to_string())
    }
}

fn build_api_url(query: &BrowseQuery) -> String {
    let q = if query.slug.starts_with("http") {
        // Try to extract a category name from /cat/<name>/ URLs first.
        if let Some(cat) = extract_category_from_url(&query.slug) {
            cat
        } else if matches!(query.kind, BrowseKind::Category | BrowseKind::Tag) {
            // Fallback: extract the last meaningful path segment from the URL
            // (e.g. /tag/japanese-uncensored/ → japanese-uncensored)
            let seg = query
                .slug
                .split('/')
                .rfind(|s| !s.is_empty())
                .filter(|s| *s != "cat")
                .map(|s| s.trim_matches('/').to_string())
                .filter(|s| !s.is_empty());
            seg.unwrap_or_default()
        } else {
            "all".to_string()
        }
    } else if query.slug.is_empty() {
        "all".to_string()
    } else {
        query.slug.clone()
    };

    // Fallback to "all" if we couldn't extract a query.
    let q = if q.is_empty() { "all" } else { q.as_str() };

    let order = query
        .filters
        .sort
        .as_deref()
        .filter(|s| eporner_options().sorts.iter().any(|o| o.id == *s))
        .unwrap_or("latest");
    let mut url = format!(
        "{API_SEARCH}?query={}&per_page=24&page={}&thumbsize=big&order={order}",
        query_slug(q),
        query.page.max(1),
    );

    if let Some(orient) = &query.orientation {
        url.push_str(&format!("&gay={}", orient_to_eporner_gay(*orient)));
    }

    url
}

/// HTML listing URL with category include/exclude. The page number goes
/// before the sort segment (/tag/redhead/2/longest/); the reverse order
/// redirects back to page 1.
fn build_filtered_html_url(query: &BrowseQuery) -> String {
    let base = match query.kind {
        BrowseKind::Category => format!("{BASE}/cat/{}/", path_slug(&query.slug)),
        // Tag slugs keep their case; lowercasing turns them into a 404.
        BrowseKind::Tag
            if !query.slug.contains(',')
                && !query.slug.trim().is_empty()
                && query
                    .slug
                    .trim()
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-') =>
        {
            format!("{BASE}/tag/{}/", query.slug.trim())
        }
        _ => {
            let q = crate::models::split_tags(&query.slug).join(" ");
            let q = if q.trim().is_empty() {
                "all".to_string()
            } else {
                q
            };
            format!("{BASE}/tag/{}/", path_slug(&q.replace(' ', "-")))
        }
    };
    let mut url = base;
    if query.page > 1 {
        url.push_str(&format!("{}/", query.page));
    }
    let sort = match query.filters.sort.as_deref() {
        Some("latest") => Some("recent"),
        Some("most-popular") => Some("most-viewed"),
        Some(s @ ("top-rated" | "top-weekly" | "top-monthly" | "longest" | "shortest")) => Some(s),
        _ => None,
    };
    if let Some(sort) = sort {
        url.push_str(&format!("{sort}/"));
    }
    // Category slugs only ([a-z0-9-]); anything else is dropped.
    let clean = |v: &Option<String>| {
        v.as_deref()
            .map(crate::models::split_tags)
            .unwrap_or_default()
            .into_iter()
            .map(|c| c.to_ascii_lowercase())
            .filter(|c| c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-'))
            .collect::<Vec<_>>()
            .join(",")
    };
    crate::sites::urls::with_query(
        &url,
        &[
            ("include", &clean(&query.filters.include)),
            ("exclude", &clean(&query.filters.exclude)),
        ],
    )
}

/// Video cards on Eporner HTML listings:
/// `<div class="mb…" data-id=…><a href="/video-<id>/<slug>/"><img src="<thumb>" …>`
/// `<p class="mbtit"><a …>Title</a></p>… <span class="mbtim" …>MM:SS</span>`.
fn parse_listing_html(html: &str, site_id: &str) -> Vec<MediaItem> {
    use std::sync::LazyLock;
    static HREF: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"href="(/video-([A-Za-z0-9]+)/[^"]*)""#).expect("href")
    });
    static TITLE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"<p class="mbtit"><a [^>]*>([^<]+)</a>"#).expect("title")
    });
    static THUMB: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"<img [^>]*src="(https://[^"]+)""#).expect("thumb"));
    static DUR: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"class="mbtim"[^>]*>([\d:]+)<"#).expect("duration"));
    // Card wrappers are class="mb" / class="mb hdy"; inner divs (mbimg,
    // mbunder, …) share the prefix, so split on the exact class token.
    static CARD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"<div class="mb[ "]"#).expect("card"));
    let mut seen = std::collections::HashSet::new();
    CARD.split(html)
        .skip(1)
        .filter_map(|block| {
            let href = HREF.captures(block)?;
            let id = href.get(2)?.as_str().to_string();
            if !seen.insert(id.clone()) {
                return None;
            }
            let title = TITLE.captures(block)?.get(1)?.as_str();
            let url = format!("{BASE}{}", href.get(1)?.as_str());
            Some(MediaItem {
                id: url.clone(),
                title: html_escape::decode_html_entities(title).trim().to_string(),
                url,
                thumbnail: THUMB.captures(block).map(|c| c[1].to_string()),
                duration: DUR.captures(block).and_then(|c| parse_clock(&c[1])),
                site_id: site_id.to_string(),
                performers: vec![],
                tags: vec![],
                description: None,
                channel: None,
                is_live: None,
                viewers: None,
                age: None,
                gender: None,
                stream_url: None,
                embed_url: None,
                locked: None,
            })
        })
        .collect()
}

/// "675:17" / "1:02:03" → seconds.
fn parse_clock(s: &str) -> Option<u32> {
    s.split(':')
        .try_fold(0u32, |acc, part| Some(acc * 60 + part.parse::<u32>().ok()?))
}

/// Tag index sections: "tags" (top 500 on /cats/) and one per letter.
fn eporner_tag_groups() -> Vec<crate::models::FilterOption> {
    use crate::models::FilterOption;
    std::iter::once(FilterOption::new("tags", "Tags"))
        .chain(
            ('a'..='z')
                .map(|c| FilterOption::new(&c.to_string(), &c.to_ascii_uppercase().to_string())),
        )
        .collect()
}

/// `<a href="/tag/<slug>/">name</a><span>12,341</span>` (counts may read
/// "20,000+").
fn parse_tag_index(html: &str) -> Vec<SiteCategory> {
    use std::sync::LazyLock;
    static RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"<a href="/tag/([A-Za-z0-9-]+)/">([^<]+)</a><span>([\d,+]+)</span>"#)
            .expect("eporner tag index regex")
    });
    let mut seen = std::collections::HashSet::new();
    RE.captures_iter(html)
        .filter_map(|c| {
            let slug = c.get(1)?.as_str().to_string();
            seen.insert(slug.clone()).then(|| SiteCategory {
                name: html_escape::decode_html_entities(c.get(2).map_or("", |m| m.as_str()))
                    .trim()
                    .to_string(),
                slug,
                kind: BrowseKind::Tag,
                thumbnail: None,
                count: c[3]
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .ok(),
            })
        })
        .collect()
}

/// API `order` values (verified against the v2 search endpoint).
fn eporner_options() -> BrowseOptions {
    let o = |id: &str, label: &str| FilterOption::new(id, label);
    BrowseOptions {
        sorts: vec![
            o("latest", "Newest"),
            o("most-popular", "Most viewed"),
            o("top-rated", "Top rated"),
            o("top-weekly", "Top this week"),
            o("top-monthly", "Top this month"),
            o("longest", "Longest"),
            o("shortest", "Shortest"),
        ],
        filter_kinds: vec![BrowseKind::Search, BrowseKind::Tag, BrowseKind::Category],
        has_categories: true,
        include_exclude: true,
        category_groups: eporner_tag_groups(),
        ..Default::default()
    }
}

fn parse_api_json(body: &str, page: u32, site_id: &str) -> Option<BrowsePage> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let videos = v.get("videos")?.as_array()?;
    if videos.is_empty() {
        return None;
    }

    let mut items: Vec<MediaItem> = Vec::new();
    for vid in videos.iter().take(48) {
        let title = crate::sites::urls::html_unescape(
            vid.get("title")
                .and_then(|t| t.as_str())
                .unwrap_or("Untitled"),
        );

        let video_url = vid
            .get("url")
            .and_then(|u| u.as_str())
            .unwrap_or("")
            .to_string();

        let thumbnail = vid
            .get("default_thumb")
            .and_then(|t| t.get("src"))
            .and_then(|s| s.as_str())
            .or_else(|| {
                vid.get("thumbs")
                    .and_then(|t| t.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|t| t.get("src"))
                    .and_then(|s| s.as_str())
            })
            .map(|s| s.to_string());

        let duration = vid
            .get("length_sec")
            .and_then(|d| d.as_u64())
            .map(|s| s as u32);

        let keywords = vid
            .get("keywords")
            .and_then(|k| k.as_str())
            .unwrap_or("")
            .to_string();
        let tags: Vec<String> = keywords
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let views = vid.get("views").and_then(|v| v.as_u64()).map(|n| n as u32);

        items.push(MediaItem {
            id: Uuid::new_v4().to_string(),
            title: title.clone(),
            url: video_url.clone(),
            thumbnail,
            duration,
            site_id: site_id.to_string(),
            performers: vec![],
            tags,
            description: None,
            channel: None,
            is_live: None,
            viewers: views,
            age: None,
            gender: None,
            stream_url: None,
            embed_url: vid
                .get("embed")
                .and_then(|e| e.as_str())
                .map(|s| s.to_string()),
            locked: None,
        });
    }

    let total = v
        .get("total_count")
        .and_then(|t| t.as_u64())
        .map(|n| n as u32);
    let count = v.get("count").and_then(|c| c.as_u64()).unwrap_or(0) as usize;
    let has_more = count >= 24 && items.len() >= 24;

    Some(BrowsePage {
        items,
        page,
        has_more,
        total,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_index_and_exact_tag_urls() {
        let tags = parse_tag_index(
            r#"<li><a href="/tag/18/">18</a><span>20,000+</span></li><li><a href="/tag/czech-ouQ9EM84/">czech</a><span>12,341</span></li><a href="/cat/milf/">MILF</a>"#,
        );
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[0].count, Some(20_000));
        assert_eq!(tags[1].slug, "czech-ouQ9EM84");
        assert_eq!(eporner_tag_groups().len(), 27);
        let mut q = BrowseQuery {
            kind: BrowseKind::Tag,
            slug: "czech-ouQ9EM84".into(),
            page: 2,
            orientation: None,
            filters: Default::default(),
        };
        q.filters.sort = Some("longest".into());
        assert_eq!(
            build_filtered_html_url(&q),
            "https://www.eporner.com/tag/czech-ouQ9EM84/2/longest/"
        );
    }

    #[test]
    fn filtered_html_url_and_listing() {
        let mut q = BrowseQuery {
            kind: BrowseKind::Search,
            slug: "redhead".into(),
            page: 2,
            orientation: None,
            filters: Default::default(),
        };
        q.filters.sort = Some("longest".into());
        q.filters.include = Some("milf, big-tits".into());
        q.filters.exclude = Some("anal,<script>".into());
        assert_eq!(
            build_filtered_html_url(&q),
            "https://www.eporner.com/tag/redhead/2/longest/?include=milf%2Cbig-tits&exclude=anal"
        );
        let html = r#"<div class="mb hdy" data-id="1"><div class="mbimg"><a href="/video-R7ZATY8jOpO/stepsons/"><img src="https://static-ca-cdn.eporner.com/t/1_240.jpg" alt="x" /></a></div><div class="mbunder"><p class="mbtit"><a href="/video-R7ZATY8jOpO/stepsons/">Stepsons &amp; Co</a></p><p class="mbstats"><span class="mbtim" title="Duration">675:17</span></p></div></div>"#;
        let items = parse_listing_html(html, "eporner");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Stepsons & Co");
        assert_eq!(items[0].duration, Some(675 * 60 + 17));
        assert_eq!(
            items[0].url,
            "https://www.eporner.com/video-R7ZATY8jOpO/stepsons/"
        );
    }

    #[test]
    fn build_api_url_uses_query_param() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Search,
            slug: "teen".to_string(),
            page: 1,
            orientation: None,
        };
        let url = build_api_url(&q);
        assert!(url.contains("query=teen"));
        assert!(url.contains("per_page=24"));
        assert!(url.contains("page=1"));
        assert!(url.contains("order=latest"));
        assert!(!url.contains("gay="));
    }

    #[test]
    fn build_api_url_defaults_to_all_when_empty() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Search,
            slug: "".to_string(),
            page: 2,
            orientation: None,
        };
        let url = build_api_url(&q);
        assert!(url.contains("query=all"));
        assert!(url.contains("page=2"));
    }

    #[test]
    fn build_api_url_falls_back_to_all_for_non_category_url_slugs() {
        // Non-Tag/Category kinds with URL slugs should fall back to "all".
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Search,
            slug: "https://www.eporner.com/video-abc/".to_string(),
            page: 1,
            orientation: None,
        };
        let url = build_api_url(&q);
        assert!(url.contains("query=all"));
    }

    #[test]
    fn build_api_url_extracts_category_from_url() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Category,
            slug: "https://www.eporner.com/cat/japanese/".to_string(),
            page: 1,
            orientation: None,
        };
        let url = build_api_url(&q);
        assert!(url.contains("query=japanese"));
        assert!(url.contains("page=1"));
    }

    #[test]
    fn build_api_url_extracts_category_with_hyphen() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Category,
            slug: "https://www.eporner.com/cat/4k-porn/".to_string(),
            page: 3,
            orientation: None,
        };
        let url = build_api_url(&q);
        assert!(url.contains("query=4k-porn"));
        assert!(url.contains("page=3"));
    }

    #[test]
    fn build_api_url_extracts_tag_from_url() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Tag,
            slug: "https://www.eporner.com/tag/japanese-uncensored/".to_string(),
            page: 1,
            orientation: None,
        };
        let url = build_api_url(&q);
        assert!(url.contains("query=japanese-uncensored"));
    }

    #[test]
    fn extract_category_from_url_returns_category_name() {
        let url = "https://www.eporner.com/cat/japanese/";
        assert_eq!(extract_category_from_url(url), Some("japanese".to_string()));
        let url = "https://www.eporner.com/cat/4k-porn/";
        assert_eq!(extract_category_from_url(url), Some("4k-porn".to_string()));
        let url = "https://www.eporner.com/cat/anal/";
        assert_eq!(extract_category_from_url(url), Some("anal".to_string()));
        // Non-category URL returns None.
        let url = "https://www.eporner.com/tag/anal/";
        assert_eq!(extract_category_from_url(url), None);
        let url = "https://www.eporner.com/video-abc123/";
        assert_eq!(extract_category_from_url(url), None);
        // Plain slug (no http) returns None.
        assert_eq!(extract_category_from_url("japanese"), None);
        // Empty category name after /cat/ returns None.
        let url = "https://www.eporner.com/cat/";
        assert_eq!(extract_category_from_url(url), None);
    }

    #[test]
    fn build_api_url_applies_orientation() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Search,
            slug: "japanese".to_string(),
            page: 1,
            orientation: Some(BrowseOrientation::Gay),
        };
        let url = build_api_url(&q);
        assert!(url.contains("query=japanese"));
        assert!(url.contains("gay=2"));
    }

    #[test]
    fn orient_to_eporner_gay_maps_correctly() {
        assert_eq!(orient_to_eporner_gay(BrowseOrientation::Straight), "0");
        assert_eq!(orient_to_eporner_gay(BrowseOrientation::Gay), "2");
        assert_eq!(orient_to_eporner_gay(BrowseOrientation::Lesbian), "1");
        assert_eq!(orient_to_eporner_gay(BrowseOrientation::Transgender), "1");
    }

    #[test]
    fn parse_api_json_extracts_video_fields() {
        let body = r#"{
            "count": 2,
            "total_count": 2,
            "total_pages": 1,
            "videos": [
                {
                    "id": "abc123",
                    "title": "Test Video",
                    "keywords": "teen, brunette, hd",
                    "views": 1000,
                    "rate": "4.50",
                    "url": "https://www.eporner.com/video-abc123/Test-Video/",
                    "added": "2024-01-01 00:00:00",
                    "length_sec": 300,
                    "length_min": "5:00",
                    "embed": "https://www.eporner.com/embed/abc123/",
                    "default_thumb": {"src": "https://example.com/thumb.jpg", "width": 640, "height": 360}
                },
                {
                    "id": "def456",
                    "title": "Second Video",
                    "keywords": "amateur, couple",
                    "views": 500,
                    "rate": "3.80",
                    "url": "https://www.eporner.com/video-def456/Second-Video/",
                    "added": "2024-01-02 00:00:00",
                    "length_sec": 600,
                    "length_min": "10:00",
                    "embed": "https://www.eporner.com/embed/def456/",
                    "default_thumb": {"src": "https://example.com/thumb2.jpg", "width": 640, "height": 360}
                }
            ]
        }"#;
        let page = parse_api_json(body, 1, "eporner").expect("page");
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].title, "Test Video");
        assert_eq!(
            page.items[0].url,
            "https://www.eporner.com/video-abc123/Test-Video/"
        );
        assert_eq!(
            page.items[0].thumbnail.as_deref(),
            Some("https://example.com/thumb.jpg")
        );
        assert_eq!(page.items[0].duration, Some(300));
        assert_eq!(page.items[0].tags, vec!["teen", "brunette", "hd"]);
        assert_eq!(page.items[0].viewers, Some(1000));
        assert_eq!(
            page.items[0].embed_url.as_deref(),
            Some("https://www.eporner.com/embed/abc123/")
        );
        assert_eq!(page.items[1].title, "Second Video");
        assert_eq!(page.items[1].tags, vec!["amateur", "couple"]);
        assert_eq!(page.total, Some(2));
        // 2 items < per_page(24), so no more pages.
        assert!(!page.has_more);
    }

    #[test]
    fn parse_api_json_decodes_html_entities_in_title() {
        let body = r#"{
            "count": 1,
            "total_count": 1,
            "videos": [
                {
                    "id": "abc123",
                    "title": "I&#x27;m a &#34;test&#34; video",
                    "keywords": "",
                    "views": 0,
                    "url": "https://www.eporner.com/video-abc123/",
                    "length_sec": 100,
                    "default_thumb": {"src": "https://example.com/thumb.jpg"}
                }
            ]
        }"#;
        let page = parse_api_json(body, 1, "eporner").expect("page");
        assert_eq!(page.items[0].title, "I'm a \"test\" video");
    }

    #[test]
    fn parse_api_json_returns_none_for_empty_videos() {
        let body = r#"{"count": 0, "total_pages": 0, "videos": []}"#;
        assert!(parse_api_json(body, 1, "eporner").is_none());
    }

    #[test]
    fn parse_api_json_returns_none_for_invalid_json() {
        assert!(parse_api_json("not json", 1, "eporner").is_none());
    }
}
