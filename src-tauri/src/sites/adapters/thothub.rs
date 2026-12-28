use crate::error::AppResult;
use crate::models::{
    BrowseKind, BrowseOptions, BrowsePage, BrowseQuery, DownloadPlan, DownloadTool, MediaItem,
};
use crate::sites::browse_fallback::ytdlp_browse_fallback;
use crate::sites::urls::path_slug;
use crate::sites::{SiteAdapter, SiteContext};
use async_trait::async_trait;
use scraper::{Html, Selector};
use uuid::Uuid;

pub struct ThotHubAdapter;

const BASE: &str = "https://thethothub.com";

#[async_trait]
impl SiteAdapter for ThotHubAdapter {
    fn id(&self) -> &str {
        "thothub"
    }

    fn display_name(&self) -> &str {
        "ThotHub"
    }

    fn base_url(&self) -> &str {
        BASE
    }

    fn requires_cookies(&self) -> bool {
        true
    }

    fn browse_options(&self) -> BrowseOptions {
        kvs_browse_options(
            vec![BrowseKind::Search, BrowseKind::Tag, BrowseKind::Model],
            false,
        )
    }

    fn supported_kinds(&self) -> Vec<BrowseKind> {
        vec![
            BrowseKind::Tag,
            BrowseKind::Model,
            BrowseKind::Search,
            BrowseKind::Video,
        ]
    }

    async fn browse(&self, ctx: &SiteContext, query: BrowseQuery) -> AppResult<BrowsePage> {
        let url = build_browse_url(&query)?;
        let mut items = match ctx.fetch_html(&url, self.id()).await {
            Ok(html) => parse_listing(&html, self.id()),
            Err(_) => Vec::new(),
        };
        // ThotHub thumbnails are hotlink-protected (403 unless the Referer is
        // ThotHub itself), so the phone loads them through the loopback proxy.
        for item in &mut items {
            if let Some(thumb) = item.thumbnail.as_deref() {
                item.thumbnail = Some(maybe_loopback_proxy(ctx, thumb, BASE));
            }
        }
        if items.is_empty() {
            items = match ytdlp_browse_fallback(ctx, self.id(), &url, query.page, 24).await {
                Ok(fallback) => fallback,
                Err(_) => Vec::new(),
            };
        }
        let has_more = items.len() >= 24;
        Ok(BrowsePage {
            items,
            page: query.page,
            has_more,
            total: None,
            ..Default::default()
        })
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
            referer: None,
            initial_status: None,
            audio_url: None,
            max_duration_secs: None,
        })
    }
    async fn resolve_stream_url(&self, ctx: &SiteContext, url: &str) -> AppResult<String> {
        // KVS session-aware extraction: get_file only works in the session
        // that loaded the page (otherwise it redirects to the fu.mp4
        // placeholder). The mirror it redirects to refuses the WebView's own
        // Referer, so play it through the loopback proxy with ThotHub's.
        let err = match crate::sites::extractors::thothub::resolve_kvs_stream(
            ctx,
            url,
            self.id(),
            "ThotHub",
        )
        .await
        {
            Ok(stream_url) => return Ok(maybe_loopback_proxy(ctx, &stream_url, BASE)),
            Err(e) => e,
        };
        // A login-gated, private or bot-checked page won't play through
        // yt-dlp either (it has no ThotHub extractor): report why.
        if crate::sites::extractors::thothub::is_final_kvs_error(&err) {
            return Err(err);
        }

        // Fallback: yt-dlp resolves the stream. Desktop uses the sidecar binary;
        // Android routes through the youtubedl-android plugin bridge (same path
        // downloads use), so playback works wherever downloads work.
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
        let raw = match runner.run_capture_for_stream_url("yt-dlp", &args).await {
            Ok(raw) => raw,
            // yt-dlp's "Unsupported URL" says less than the resolver's error.
            Err(_) => return Err(err),
        };
        let stream_url = raw
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .ok_or_else(|| crate::error::AppError::Other("No stream URL resolved".to_string()))?
            .to_string();
        Ok(maybe_loopback_proxy(ctx, &stream_url, BASE))
    }
}

/// Rewrite CDN URLs through the local LAN proxy so the WebView can play them
/// with a proper Referer (HTML5 `<video>` cannot set Referer itself).
fn maybe_loopback_proxy(ctx: &SiteContext, stream_url: &str, referer: &str) -> String {
    #[cfg(mobile)]
    {
        if !(stream_url.starts_with("http://") || stream_url.starts_with("https://")) {
            return stream_url.to_string();
        }
        if stream_url.contains("127.0.0.1") || stream_url.contains("localhost") {
            return stream_url.to_string();
        }
        let port = ctx.lan_port();
        let token = ctx.lan_token().unwrap_or_default();
        let auth = if token.is_empty() {
            String::new()
        } else {
            format!("&token={}", urlencoding_encode(&token))
        };
        return format!(
            "http://127.0.0.1:{port}/api/media/proxy?url={}&referer={}{}",
            urlencoding_encode(stream_url),
            urlencoding_encode(referer),
            auth
        );
    }
    #[cfg(not(mobile))]
    {
        let _ = (ctx, referer);
        stream_url.to_string()
    }
}

#[cfg_attr(not(mobile), allow(dead_code))]
fn urlencoding_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn build_browse_url(query: &BrowseQuery) -> AppResult<String> {
    let path = match query.kind {
        BrowseKind::Tag | BrowseKind::Model => format!("/tags/{}/", path_slug(&query.slug)),
        BrowseKind::Search => {
            // KVS search: /search/{query}/ pages with ?from_videos=N (1-based);
            // a plain `from` offset is ignored and returns page 1 again.
            let q = path_slug(&query.slug);
            let page = (query.page > 1).then(|| query.page.to_string());
            return Ok(crate::sites::urls::with_query(
                &format!("{BASE}/search/{q}/"),
                &[
                    ("sort_by", &kvs_sort(query)),
                    ("from_videos", page.as_deref().unwrap_or("")),
                ],
            ));
        }
        BrowseKind::Video => {
            if query.slug.starts_with("http") {
                return Ok(query.slug.clone());
            }
            if query.slug.chars().all(|c| c.is_ascii_digit()) {
                format!("/videos/{}/", query.slug)
            } else {
                format!("/videos/{}/", path_slug(&query.slug))
            }
        }
        BrowseKind::Channel => format!("/channels/{}/", path_slug(&query.slug)),
        BrowseKind::Category => format!("/tags/{}/", path_slug(&query.slug)),
        BrowseKind::Livestream => {
            if query.slug.starts_with("http") {
                return Ok(query.slug.clone());
            }
            format!("/models/{}/", path_slug(&query.slug))
        }
    };

    if matches!(query.kind, BrowseKind::Video | BrowseKind::Livestream) {
        return Ok(format!("{BASE}{path}"));
    }
    // KVS list pages (tags, channels): ?from=N is the 1-based page number.
    let page = (query.page > 1).then(|| query.page.to_string());
    Ok(crate::sites::urls::with_query(
        &format!("{BASE}{path}"),
        &[
            ("sort_by", &kvs_sort(query)),
            ("from", page.as_deref().unwrap_or("")),
        ],
    ))
}

/// KVS `sort_by` values shared by ThotHub and ThisVid.
pub fn kvs_browse_options(filter_kinds: Vec<BrowseKind>, has_categories: bool) -> BrowseOptions {
    use crate::models::FilterOption;
    BrowseOptions {
        sorts: vec![
            FilterOption::new("post_date", "Newest"),
            FilterOption::new("video_viewed", "Most viewed"),
            FilterOption::new("rating", "Top rated"),
            FilterOption::new("duration", "Longest"),
            FilterOption::new("most_favourited", "Most favourited"),
        ],
        filter_kinds,
        has_categories,
        ..Default::default()
    }
}

/// Validated `sort_by` value for a KVS listing ("" = site default).
pub fn kvs_sort(query: &BrowseQuery) -> String {
    query
        .filters
        .sort
        .as_deref()
        .filter(|s| {
            kvs_browse_options(vec![], false)
                .sorts
                .iter()
                .any(|o| o.id == *s)
        })
        .unwrap_or("")
        .to_string()
}

fn is_video_href(href: &str) -> bool {
    href.contains("/videos/")
        || href.contains("/video/")
        || href.contains("/watch/")
        || href.contains("/v/")
        || href
            .trim_matches('/')
            .rsplit('/')
            .next()
            .is_some_and(|seg| seg.chars().all(|c| c.is_ascii_digit()) && !seg.is_empty())
}

fn abs_url(href: &str) -> String {
    if href.starts_with("http") {
        href.to_string()
    } else {
        format!("{BASE}/{}", href.trim_start_matches('/'))
    }
}

fn parse_listing(html: &str, site_id: &str) -> Vec<MediaItem> {
    let document = Html::parse_document(html);
    let container_selectors = [
        ".list-videos .item",
        ".list-videos",
        ".video-item",
        ".thumb-block",
        ".thumb",
        "article.post-item",
        ".post-item",
        ".card",
        ".videos-list .item",
    ];
    let link_sel = Selector::parse("a[href]").unwrap();
    let img_sel = Selector::parse("img").unwrap();

    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for sel_str in container_selectors {
        let Ok(container_sel) = Selector::parse(sel_str) else {
            continue;
        };
        for el in document.select(&container_sel) {
            let candidates: Vec<_> = el.select(&link_sel).collect();
            for a in candidates {
                let Some(href) = a.value().attr("href") else {
                    continue;
                };
                if !is_video_href(href) {
                    continue;
                }

                let url = abs_url(href);
                if !seen.insert(url.clone()) {
                    continue;
                }

                let title = crate::sites::urls::html_unescape(
                    &a.value()
                        .attr("title")
                        .map(|s| s.to_string())
                        .or_else(|| {
                            let text = a.text().collect::<String>();
                            let trimmed = text.trim();
                            if trimmed.is_empty() {
                                None
                            } else {
                                Some(trimmed.to_string())
                            }
                        })
                        .unwrap_or_else(|| "Untitled".to_string()),
                );

                if is_junk_title(&title) {
                    continue;
                }
                // Private videos (`<div class="item private">`) only play for
                // logged-in members; flag them so a tap doesn't look like a
                // broken player. "-private" in the results filter hides them.
                let private = el.value().classes().any(|c| c == "private");
                let title = if private {
                    format!("🔒 {title}")
                } else {
                    title
                };

                let thumbnail = el
                    .select(&img_sel)
                    .find_map(|img| {
                        img.value()
                            .attr("data-original")
                            .or_else(|| img.value().attr("data-src"))
                            .or_else(|| img.value().attr("src"))
                            .filter(|s| !s.starts_with("data:"))
                            .map(abs_url)
                    })
                    .or_else(|| {
                        a.select(&img_sel).find_map(|img| {
                            img.value()
                                .attr("data-original")
                                .or_else(|| img.value().attr("data-src"))
                                .or_else(|| img.value().attr("src"))
                                .filter(|s| !s.starts_with("data:"))
                                .map(abs_url)
                        })
                    });

                items.push(MediaItem {
                    id: Uuid::new_v4().to_string(),
                    title,
                    url,
                    thumbnail,
                    duration: None,
                    site_id: site_id.to_string(),
                    performers: vec![],
                    tags: if private {
                        vec!["private".to_string()]
                    } else {
                        vec![]
                    },
                    description: None,
                    channel: None,
                    is_live: None,
                    viewers: None,
                    age: None,
                    gender: None,
                    stream_url: None,
                    embed_url: None,
                    locked: private.then_some(true),
                });

                if items.len() >= 48 {
                    return items;
                }
            }
        }
        if items.len() >= 12 {
            break;
        }
    }

    items
}

fn is_junk_title(title: &str) -> bool {
    let t = title.to_lowercase();
    t.contains("go to thothub.to and watch")
        || t.contains("fuck leechers")
        || t.contains("leechers")
        || t.contains("watch on thothub")
        || t.contains("please visit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kvs_paging_and_sort() {
        let mut q = BrowseQuery {
            kind: BrowseKind::Search,
            slug: "amateur".into(),
            page: 2,
            orientation: None,
            filters: Default::default(),
        };
        q.filters.sort = Some("video_viewed".into());
        assert_eq!(
            build_browse_url(&q).unwrap(),
            "https://thethothub.com/search/amateur/?sort_by=video_viewed&from_videos=2"
        );
        q.kind = BrowseKind::Tag;
        q.filters.sort = Some("bogus".into());
        assert_eq!(
            build_browse_url(&q).unwrap(),
            "https://thethothub.com/tags/amateur/?from=2"
        );
    }
    use std::fs;

    #[test]
    fn build_model_url() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Model,
            slug: "sweetie fox".to_string(),
            page: 1,
            orientation: None,
        };
        assert!(build_browse_url(&q).unwrap().contains("/tags/sweetie-fox/"));
        assert!(build_browse_url(&q).unwrap().contains("thethothub.com"));
    }

    #[test]
    fn build_search_url_uses_query_param() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Search,
            slug: "sweetie fox".to_string(),
            page: 1,
            orientation: None,
        };
        let url = build_browse_url(&q).unwrap();
        assert!(
            url.contains("/search/sweetie-fox/"),
            "unexpected search url: {url}"
        );
    }

    #[test]
    fn build_video_url_numeric() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Video,
            slug: "286350".to_string(),
            page: 1,
            orientation: None,
        };
        assert!(build_browse_url(&q).unwrap().contains("/videos/286350/"));
    }

    #[test]
    fn parse_fixture_search_page() {
        let html = fs::read_to_string("tests/fixtures/thothub_search.html")
            .expect("fixture thothub_search.html");
        let items = parse_listing(&html, "thothub");
        assert!(!items.is_empty(), "expected videos from fixture");
        assert!(items.iter().all(|i| i.url.contains("thothub")));
        assert!(items.iter().all(|i| i.locked.is_none()));
    }

    #[test]
    fn parse_private_listing_sets_locked() {
        let html = r#"
          <div class="list-videos">
            <div class="item private">
              <a href="/videos/1/private-clip/" title="Private Clip">Private Clip</a>
            </div>
            <div class="item">
              <a href="/videos/2/public-clip/" title="Public Clip">Public Clip</a>
            </div>
          </div>"#;
        let items = parse_listing(html, "thothub");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].locked, Some(true));
        assert!(items[0].tags.iter().any(|t| t == "private"));
        assert!(items[0].title.contains("Private Clip"));
        assert_eq!(items[1].locked, None);
    }

    #[test]
    fn is_junk_title_filters_leecher_messages() {
        assert!(is_junk_title("go to thothub.to and watch, fuck leechers"));
        assert!(is_junk_title("Please visit thothub.to to watch"));
        assert!(is_junk_title("some video — fuck leechers"));
        assert!(!is_junk_title("some legit video title"));
        assert!(!is_junk_title(""));
    }
}
