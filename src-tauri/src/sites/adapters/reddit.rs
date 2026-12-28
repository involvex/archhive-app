use crate::error::{AppError, AppResult};
use crate::models::{BrowseKind, BrowsePage, BrowseQuery, DownloadPlan, DownloadTool, MediaItem};
use crate::sites::browse_fallback::ytdlp_browse_fallback;
use crate::sites::urls::{path_slug, query_slug};
use crate::sites::{SiteAdapter, SiteContext};
use async_trait::async_trait;
use uuid::Uuid;

const OLD_BASE: &str = "https://old.reddit.com";

pub struct RedditAdapter;

#[async_trait]
impl SiteAdapter for RedditAdapter {
    fn id(&self) -> &str {
        "reddit"
    }

    fn display_name(&self) -> &str {
        "Reddit"
    }

    fn base_url(&self) -> &str {
        "https://www.reddit.com"
    }

    fn supported_kinds(&self) -> Vec<BrowseKind> {
        vec![BrowseKind::Channel, BrowseKind::Search, BrowseKind::Video]
    }

    fn browse_options(&self) -> crate::models::BrowseOptions {
        reddit_options()
    }

    async fn browse(&self, ctx: &SiteContext, query: BrowseQuery) -> AppResult<BrowsePage> {
        let url = build_browse_url(&query)?;
        let html = ctx.fetch_html(&url, "reddit").await?;
        let mut items = parse_reddit(&html);
        if items.is_empty() {
            items = match ytdlp_browse_fallback(ctx, self.id(), &url, query.page, 30).await {
                Ok(fallback) => fallback,
                Err(_) => Vec::new(),
            };
        }
        if items.is_empty() {
            return Err(crate::error::AppError::Site(
                "No Reddit posts found. Reddit now hides listings from logged-out visitors: \
                 use Settings → Cookies → Log in for Reddit, then try again."
                    .to_string(),
            ));
        }
        let has_more = items.len() >= 25;
        Ok(BrowsePage {
            items,
            page: query.page,
            has_more,
            total: None,
            ..Default::default()
        })
    }

    async fn resolve_stream_url(&self, ctx: &SiteContext, url: &str) -> AppResult<String> {
        if let Ok(Some(direct_url)) =
            crate::sites::extractors::reddit::extract_download_url(ctx, url).await
        {
            return Ok(direct_url);
        }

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
            .find(|line| !line.is_empty())
            .ok_or_else(|| AppError::Other("No stream URL resolved".to_string()))?
            .to_string();
        Ok(stream_url)
    }

    async fn resolve_download(
        &self,
        ctx: &SiteContext,
        item: &MediaItem,
    ) -> AppResult<DownloadPlan> {
        if let Ok(Some(direct_url)) =
            crate::sites::extractors::reddit::extract_download_url(ctx, &item.url).await
        {
            let enriched = crate::sites::extractors::reddit::extract_info(ctx, &item.url).await;
            let (performers, channel, thumbnail, duration) = enriched
                .as_ref()
                .ok()
                .map(|m| {
                    (
                        m.performers.clone(),
                        m.channel.clone(),
                        m.thumbnail.clone(),
                        m.duration,
                    )
                })
                .unwrap_or_default();
            return Ok(DownloadPlan {
                url: direct_url,
                output_template: "reddit/%(title)s.%(ext)s".to_string(),
                tool: DownloadTool::DirectHttp,
                title: Some(item.title.clone()),
                performers,
                tags: vec!["reddit".to_string()],
                adapter_id: "reddit".to_string(),
                thumbnail_url: thumbnail.or(item.thumbnail.clone()),
                duration: duration.or(item.duration),
                channel,
                referer: None,
                initial_status: None,
                audio_url: None,
                max_duration_secs: None,
            });
        }

        let tool = crate::downloads::image::resolve_download_tool(&item.url, "reddit");
        Ok(DownloadPlan {
            url: item.url.clone(),
            output_template: "reddit/%(title)s.%(ext)s".to_string(),
            tool,
            title: Some(item.title.clone()),
            performers: vec![],
            tags: vec!["reddit".to_string()],
            adapter_id: "reddit".to_string(),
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

fn build_browse_url(query: &BrowseQuery) -> AppResult<String> {
    let f = &query.filters;
    let pick = |v: &Option<String>, list: &[crate::models::FilterOption]| {
        v.as_deref()
            .filter(|s| list.iter().any(|o| o.id == *s))
            .unwrap_or("")
            .to_string()
    };
    let opts = reddit_options();
    let sort = pick(&f.sort, &opts.sorts);
    let period = pick(&f.period, &opts.periods);
    Ok(match query.kind {
        BrowseKind::Search => {
            // Search has no "rising"; keep the default relevance for it.
            let sort = if sort == "rising" {
                String::new()
            } else {
                sort
            };
            crate::sites::urls::with_query(
                &format!("{OLD_BASE}/search?q={}&type=link", query_slug(&query.slug)),
                &[
                    ("sort", if sort.is_empty() { "relevance" } else { &sort }),
                    ("t", &period),
                ],
            )
        }
        BrowseKind::Video if query.slug.starts_with("http") => query.slug.clone(),
        _ => {
            // /r/<sub>/<sort>/?t=<period>
            let base = format!("{OLD_BASE}/r/{}/", path_slug(&query.slug));
            let base = if sort.is_empty() {
                base
            } else {
                format!("{base}{sort}/")
            };
            let period = if matches!(sort.as_str(), "top" | "controversial") {
                period
            } else {
                String::new()
            };
            crate::sites::urls::with_query(&base, &[("t", &period)])
        }
    })
}

fn reddit_options() -> crate::models::BrowseOptions {
    use crate::models::FilterOption as O;
    crate::models::BrowseOptions {
        sorts: vec![
            O::new("hot", "Hot"),
            O::new("new", "New"),
            O::new("top", "Top"),
            O::new("rising", "Rising"),
        ],
        periods: vec![
            O::new("hour", "Past hour"),
            O::new("day", "Today"),
            O::new("week", "This week"),
            O::new("month", "This month"),
            O::new("year", "This year"),
            O::new("all", "All time"),
        ],
        filter_kinds: vec![BrowseKind::Channel, BrowseKind::Search],
        ..Default::default()
    }
}

fn parse_reddit(html: &str) -> Vec<MediaItem> {
    use scraper::{Html, Selector};
    let document = Html::parse_document(html);
    let selectors = [
        "a.search-title",
        ".thing .title a.title",
        ".search-result a.title",
        "a[data-click-id='body']",
    ];
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for sel_str in selectors {
        let Ok(sel) = Selector::parse(sel_str) else {
            continue;
        };
        for el in document.select(&sel) {
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            if !href.contains("/comments/") && !href.contains("v.redd.it") {
                continue;
            }
            if href.contains("/user/") || href.contains("/wiki/") {
                continue;
            }
            let url = if href.starts_with("http") {
                href.to_string()
            } else {
                format!("https://www.reddit.com{href}")
            };
            if !seen.insert(url.clone()) {
                continue;
            }
            let title = crate::sites::urls::html_unescape(
                &el.value()
                    .attr("title")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| el.text().collect::<String>().trim().to_string()),
            );
            if title.is_empty() {
                continue;
            }
            items.push(MediaItem {
                id: Uuid::new_v4().to_string(),
                title,
                url,
                thumbnail: None,
                duration: None,
                site_id: "reddit".to_string(),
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
            });
            if items.len() >= 30 {
                return items;
            }
        }
        if !items.is_empty() {
            break;
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_url_encodes_spaces() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Search,
            slug: "sweetie fox".to_string(),
            page: 1,
            orientation: None,
        };
        let url = build_browse_url(&q).unwrap();
        assert!(url.starts_with(OLD_BASE));
        assert!(url.contains("q=sweetie"));
    }

    #[test]
    fn channel_uses_old_reddit() {
        let q = BrowseQuery {
            filters: Default::default(),
            kind: BrowseKind::Channel,
            slug: "nsfw".to_string(),
            page: 1,
            orientation: None,
        };
        assert_eq!(
            build_browse_url(&q).unwrap(),
            "https://old.reddit.com/r/nsfw/"
        );
    }
}
