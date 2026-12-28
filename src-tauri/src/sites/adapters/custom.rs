use crate::error::{AppError, AppResult};
use crate::models::{BrowseKind, BrowsePage, BrowseQuery, DownloadPlan, DownloadTool, MediaItem};
use crate::sites::browse_fallback::ytdlp_browse_fallback;
use crate::sites::{SiteAdapter, SiteContext};
use async_trait::async_trait;

pub struct CustomUrlAdapter;

fn normalize_url(slug: &str) -> AppResult<String> {
    let trimmed = slug.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("URL is required.".into()));
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Ok(trimmed.to_string());
    }
    Ok(format!("https://{trimmed}"))
}

#[async_trait]
impl SiteAdapter for CustomUrlAdapter {
    fn id(&self) -> &str {
        "custom"
    }

    fn display_name(&self) -> &str {
        "Custom URL"
    }

    fn base_url(&self) -> &str {
        // Non-empty placeholder: Custom URL has no fixed origin, but SiteRegistry
        // and studio-from-URL guards expect every adapter to report a base_url.
        "custom://"
    }

    fn supported_kinds(&self) -> Vec<BrowseKind> {
        vec![BrowseKind::Video]
    }

    async fn browse(&self, ctx: &SiteContext, query: BrowseQuery) -> AppResult<BrowsePage> {
        let url = normalize_url(&query.slug)?;
        match ytdlp_browse_fallback(ctx, self.id(), &url, query.page, 24).await {
            Ok(items) if items.len() > 1 => {
                let has_more = items.len() >= 24;
                Ok(BrowsePage {
                    items,
                    page: query.page,
                    has_more,
                    total: None,
                    ..Default::default()
                })
            }
            Ok(items) if !items.is_empty() => Ok(BrowsePage {
                items,
                page: query.page,
                has_more: false,
                total: Some(1),
                ..Default::default()
            }),
            _ => Ok(BrowsePage {
                items: vec![MediaItem {
                    id: url.clone(),
                    title: url.clone(),
                    url,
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
            }),
        }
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
            .ok_or_else(|| crate::error::AppError::Other("No stream URL resolved".to_string()))?
            .to_string();
        Ok(stream_url)
    }
}
