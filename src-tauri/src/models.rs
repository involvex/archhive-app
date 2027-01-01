use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BrowseKind {
    Tag,
    Model,
    Channel,
    Search,
    Video,
    Category,
    Livestream,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum BrowseOrientation {
    #[default]
    Straight,
    Gay,
    Lesbian,
    Transgender,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: String,
    pub title: String,
    pub url: String,
    pub thumbnail: Option<String>,
    pub duration: Option<u32>,
    pub site_id: String,
    pub performers: Vec<String>,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_live: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gender: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embed_url: Option<String>,
    /// True when the listing marks the video private, locked, or otherwise unplayable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BrowsePage {
    pub items: Vec<MediaItem>,
    pub page: u32,
    pub has_more: bool,
    pub total: Option<u32>,
    /// True when this page was served from the local browse_cache table.
    #[serde(default)]
    pub from_cache: bool,
    /// Age of the cached payload in seconds when `from_cache` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_age_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseQuery {
    pub kind: BrowseKind,
    pub slug: String,
    pub page: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<BrowseOrientation>,
    /// Site-side sort / filter selection (ids from the adapter's `BrowseOptions`).
    #[serde(default)]
    pub filters: BrowseFilters,
}

/// Sort and filter choices for a browse request. Each value is an option `id`
/// advertised by the site in [`BrowseOptions`]; `None` means the site default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseFilters {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<String>,
    /// Categories results must have (comma-separated slugs; sites with
    /// `BrowseOptions::include_exclude`, e.g. Eporner `?include=`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include: Option<String>,
    /// Categories to leave out (comma-separated slugs, e.g. Eporner `?exclude=`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude: Option<String>,
    /// One tag narrowing a category listing (sites with
    /// `BrowseOptions::category_tag_filter`, e.g. ThisVid `?tag=`).
    /// Stripchat livestream listings also use this for the septaent
    /// category (`girls` / `men`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// ISO 3166-1 alpha-2 country filter for Stripchat livestream listings
    /// (septaent `modelsCountry`). Other sites ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

impl BrowseFilters {
    pub fn is_empty(&self) -> bool {
        self.sort.is_none()
            && self.period.is_none()
            && self.duration.is_none()
            && self.quality.is_none()
            && self.include.is_none()
            && self.exclude.is_none()
            && self.tag.is_none()
            && self.country.is_none()
    }

    /// Stable cache-key suffix (empty when no filter is set).
    pub fn cache_key(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let mut key = format!(
            "|s={}|p={}|d={}|q={}",
            self.sort.as_deref().unwrap_or(""),
            self.period.as_deref().unwrap_or(""),
            self.duration.as_deref().unwrap_or(""),
            self.quality.as_deref().unwrap_or("")
        );
        if self.include.is_some() || self.exclude.is_some() {
            key.push_str(&format!(
                "|i={}|x={}",
                self.include.as_deref().unwrap_or(""),
                self.exclude.as_deref().unwrap_or("")
            ));
        }
        if let Some(tag) = &self.tag {
            key.push_str(&format!("|t={tag}"));
        }
        if let Some(country) = &self.country {
            key.push_str(&format!("|c={country}"));
        }
        key
    }

    /// Normalize empty strings (from query params / UI) to `None`.
    pub fn normalized(self) -> Self {
        let f = |v: Option<String>| v.filter(|s| !s.trim().is_empty());
        Self {
            sort: f(self.sort),
            period: f(self.period),
            duration: f(self.duration),
            quality: f(self.quality),
            include: f(self.include),
            exclude: f(self.exclude),
            tag: f(self.tag),
            country: f(self.country),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterOption {
    pub id: String,
    pub label: String,
}

impl FilterOption {
    pub fn new(id: &str, label: &str) -> Self {
        Self {
            id: id.to_string(),
            label: label.to_string(),
        }
    }
}

/// What a site supports for sorting / filtering / category listing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseOptions {
    #[serde(default)]
    pub sorts: Vec<FilterOption>,
    #[serde(default)]
    pub periods: Vec<FilterOption>,
    #[serde(default)]
    pub durations: Vec<FilterOption>,
    #[serde(default)]
    pub qualities: Vec<FilterOption>,
    /// Browse kinds the filters apply to (others ignore them).
    #[serde(default)]
    pub filter_kinds: Vec<BrowseKind>,
    /// True when `list_site_categories` returns entries for this site.
    #[serde(default)]
    pub has_categories: bool,
    /// How many tags/categories one URL can intersect exactly (a tag/category
    /// slug of `a,b,…`). Beyond this — or 0 — combined tags are run as a word
    /// search instead (relevance-ranked, not a strict match).
    #[serde(default)]
    pub combine_tags: u8,
    /// Index sections fetched one at a time (e.g. XVIDEOS `/tags/a`), for
    /// tag sets too large to load at once. Empty = one flat list.
    #[serde(default)]
    pub category_groups: Vec<FilterOption>,
    /// Results can be narrowed to / exclude categories from the site's index
    /// (`BrowseFilters::include` / `exclude`).
    #[serde(default)]
    pub include_exclude: bool,
    /// Category listings can be narrowed to one tag (`BrowseFilters::tag`).
    #[serde(default)]
    pub category_tag_filter: bool,
    /// Most categories `BrowseFilters::include` may hold (0 = no limit).
    #[serde(default)]
    pub max_include: u8,
    /// Most categories `BrowseFilters::exclude` may hold (0 = no limit).
    #[serde(default)]
    pub max_exclude: u8,
    /// Listing kinds that take only `exclude`, not `include`.
    #[serde(default)]
    pub exclude_only_kinds: Vec<BrowseKind>,
}

/// Separator for combined tags in a Tag/Category slug (`milf,anal`). Tag slugs
/// themselves never contain commas.
pub const TAG_SEPARATOR: char = ',';

/// `"milf, anal,"` → `["milf", "anal"]`.
pub fn split_tags(slug: &str) -> Vec<String> {
    slug.split(TAG_SEPARATOR)
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

/// One entry of a site's category / tag index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteCategory {
    pub name: String,
    /// Slug to browse with `kind`.
    pub slug: String,
    pub kind: BrowseKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteInfo {
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    pub supported_kinds: Vec<BrowseKind>,
    pub requires_cookies: bool,
    #[serde(default)]
    pub browse_options: BrowseOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Pending,
    Active,
    Paused,
    WaitingForWifi,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkImportResult {
    pub queued: u32,
    pub expanded: u32,
    pub skipped: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    pub url: String,
    pub adapter: String,
    pub status: DownloadStatus,
    pub progress: f32,
    pub output_path: Option<String>,
    pub error: Option<String>,
    pub title: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub retry_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_retry_at: Option<String>,
    /// Persisted queue rank (lower starts first). Assigned on insert; updated
    /// by `reorder_downloads`. Independent of `created_at`.
    #[serde(default)]
    pub sort_order: i64,
    /// RFC3339 UTC instant after which a pending job may start (R32).
    /// `None` means the job is eligible immediately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_after: Option<String>,
    /// 1-based position in the active queue (pending + active jobs ahead,
    /// plus one). `None` when the backend hasn't computed it yet. Mobile
    /// surfaces this as "#N in queue" so users know how long they'll wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_position: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadPlan {
    pub url: String,
    pub output_template: String,
    pub tool: DownloadTool,
    pub title: Option<String>,
    pub performers: Vec<String>,
    pub tags: Vec<String>,
    pub adapter_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// HTTP Referer to send for [`DownloadTool::DirectHttp`] downloads.
    /// Needed by Referer-gated CDNs (e.g. PornHub's phncdn).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referer: Option<String>,
    /// Initial download status (e.g., WaitingForWifi). If None, defaults to Pending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_status: Option<DownloadStatus>,
    /// Separate audio HLS URL for split A/V live streams (Chaturbate).
    /// When set, ffmpeg remuxes with dual `-i` inputs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_url: Option<String>,
    /// Hard ffmpeg `-t` cap in seconds (R27 live record). Distinct from
    /// [`Self::duration`], which is only used for progress fraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_duration_secs: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadTool {
    YtDlp,
    GalleryDl,
    DirectHttp,
    /// HLS playlist saved to MP4 via ffmpeg stream-copy. Used when only a
    /// gated `.m3u8` exists (e.g. PornHub): ffmpeg sends Referer/Cookie
    /// headers that plain HTTP and `<video>` cannot.
    FfmpegHls,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub id: String,
    pub title: String,
    pub path: Option<String>,
    pub duration: Option<u32>,
    pub thumb: Option<String>,
    pub source_url: Option<String>,
    pub studio_id: Option<String>,
    pub studio_name: Option<String>,
    pub date: Option<String>,
    pub rating: Option<u8>,
    pub performers: Vec<String>,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oshash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// StashDB / stash-box scene id (UUID on the remote box). Set by Enrich.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stash_id: Option<String>,
    /// Last StashDB enrichment timestamp (RFC3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stashdb_updated_at: Option<String>,
    /// SFW / NSFW / Explicit (R31). Missing values deserialize as NSFW.
    #[serde(default)]
    pub content_rating: ContentRating,
}

/// Library content rating used by R31 filters and the Explicit PIN gate.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ContentRating {
    Sfw,
    #[default]
    Nsfw,
    Explicit,
}

impl ContentRating {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sfw" => Self::Sfw,
            "explicit" => Self::Explicit,
            _ => Self::Nsfw,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sfw => "sfw",
            Self::Nsfw => "nsfw",
            Self::Explicit => "explicit",
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            Self::Sfw => 0,
            Self::Nsfw => 1,
            Self::Explicit => 2,
        }
    }

    /// SQL predicate limiting `scenes.content_rating` to this maximum.
    pub fn sql_at_most(self, column: &str) -> String {
        match self {
            Self::Sfw => format!("COALESCE({column}, 'nsfw') = 'sfw'"),
            Self::Nsfw => format!("COALESCE({column}, 'nsfw') IN ('sfw', 'nsfw')"),
            Self::Explicit => "1=1".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Performer {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub image: Option<String>,
    pub favorite: bool,
    /// V2 BodyMatch cup size (canonical `CupId`: A,B,C,D,DD,F,G,H+,big-tits,huge-tits).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cup_size: Option<String>,
    /// V2 BodyMatch hair color (blonde,brunette,black,red,auburn).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hair_color: Option<String>,
    /// StashDB / stash-box performer id. Set by Enrich.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stash_id: Option<String>,
    pub scene_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub scene_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Studio {
    /// Stable slug derived from the display name (URL-safe).
    pub id: String,
    pub name: String,
    pub url: Option<String>,
    #[serde(default)]
    pub scene_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EngineMode {
    Local,
    RemoteLan,
    Standalone,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SceneSort {
    #[default]
    Newest,
    Name,
    Downloaded,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThumbnailQuality {
    #[default]
    Original,
    Low,
    Medium,
    High,
}

impl ThumbnailQuality {
    /// Max edge (px) for the data-saver `{stem}.lq.jpg` sidecar (R09).
    pub fn lq_max_edge(self) -> u32 {
        match self {
            Self::Low => 240,
            Self::Medium => 480,
            Self::High => 720,
            // Still emit a milder data-saver copy when "original" is selected.
            Self::Original => 960,
        }
    }

    /// JPEG quality (1–100) for the data-saver `{stem}.lq.jpg` sidecar (R09).
    pub fn lq_jpeg_quality(self) -> u8 {
        match self {
            Self::Low => 40,
            Self::Medium => 60,
            Self::High => 75,
            Self::Original => 80,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum DownloadQuality {
    Best,
    #[default]
    #[serde(rename = "1080")]
    Height1080,
    #[serde(rename = "720")]
    Height720,
    #[serde(rename = "480")]
    Height480,
}

impl DownloadQuality {
    /// Numeric rank for min() capping (higher = better / larger).
    pub fn rank(self) -> u8 {
        match self {
            Self::Best => 4,
            Self::Height1080 => 3,
            Self::Height720 => 2,
            Self::Height480 => 1,
        }
    }

    pub fn min_quality(self, other: Self) -> Self {
        if self.rank() <= other.rank() {
            self
        } else {
            other
        }
    }
}

/// Cap download height on metered networks (distinct from Wi‑Fi-only pause).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DataSaverMode {
    #[default]
    Off,
    OnMetered,
    Always,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub engine_mode: EngineMode,
    pub library_path: String,
    pub naming_template: String,
    /// Optional per-site (adapter id) naming templates. Missing/blank → `naming_template`.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub naming_template_overrides: HashMap<String, String>,
    pub lan_enabled: bool,
    pub lan_port: u16,
    pub lan_token: Option<String>,
    /// Extra labeled LAN API tokens (R28). Primary host secret stays in `lan_token`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lan_tokens: Vec<LanTokenRecord>,
    pub remote_host: Option<String>,
    pub remote_token: Option<String>,
    #[serde(default = "default_phash_threshold")]
    pub phash_threshold: u8,
    #[serde(default = "default_close_to_tray")]
    pub close_to_tray: bool,
    #[serde(default = "default_minimize_to_tray")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_tray_hotkey")]
    pub tray_hotkey: Option<String>,
    #[serde(default)]
    pub download_quality: DownloadQuality,
    #[serde(default = "default_prefer_mp4")]
    pub prefer_mp4: bool,
    #[serde(default = "default_lan_auth_enabled")]
    pub lan_auth_enabled: bool,
    #[serde(default = "default_auto_tag_rules")]
    pub auto_tag_rules: Vec<String>,
    /// Merge yt-dlp dump-json tags/categories/uploader into the scene on download complete.
    #[serde(default = "default_auto_tag_from_ytdlp")]
    pub auto_tag_from_ytdlp: bool,
    #[serde(default = "default_trending_sites")]
    pub trending_sites: Vec<String>,
    #[serde(default = "default_download_max_retries")]
    pub download_max_retries: u32,
    #[serde(default = "default_download_retry_delay_seconds")]
    pub download_retry_delay_seconds: u32,
    /// Max parallel download jobs (1–4). Takes effect for newly started jobs.
    #[serde(default = "default_download_max_concurrent")]
    pub download_max_concurrent: u32,
    /// Global yt-dlp `--limit-rate` token (e.g. `500K`, `2M`). Empty/None = unlimited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_rate_limit: Option<String>,
    #[serde(default = "default_theme")]
    pub theme: AppTheme,
    /// Fraction of duration after which a scene counts as watched (0.5–1.0).
    #[serde(default = "default_watched_threshold")]
    pub watched_threshold: f32,
    /// Watchlist poller interval in minutes (#19 auto-queue pairing).
    #[serde(default = "default_watch_poll_interval_mins")]
    pub watch_poll_interval_mins: u32,
    /// Auto-advance to the next scene in the playlist when playback ends (#24).
    #[serde(default = "default_auto_advance_next")]
    pub auto_advance_next: bool,
    /// Hold a screen wake lock while the player is open (Q33).
    #[serde(default = "default_keep_screen_on")]
    pub keep_screen_on: bool,
    /// Schedule-based theme: when dark mode starts (HH:MM, e.g. "19:00"). (#29)
    #[serde(default = "default_theme_schedule_from")]
    pub theme_schedule_from: String,
    /// Schedule-based theme: when light mode starts (HH:MM, e.g. "07:00"). (#29)
    #[serde(default = "default_theme_schedule_to")]
    pub theme_schedule_to: String,
    /// Download only on Wi-Fi (default ON on mobile). (#45)
    #[serde(default = "default_download_on_wifi_only")]
    pub download_on_wifi_only: bool,
    /// Pause downloads when battery saver is active (default ON on mobile). (#45)
    #[serde(default = "default_pause_on_battery_saver")]
    pub pause_on_battery_saver: bool,
    /// Cap yt-dlp height on metered / always (default OnMetered on mobile).
    #[serde(default = "default_data_saver")]
    pub data_saver: DataSaverMode,
    /// Thumbnail quality for library grid (default Original). (#49)
    #[serde(default)]
    pub thumb_quality: ThumbnailQuality,
    /// Has the first-run wizard been completed? (#73)
    #[serde(default)]
    pub wizard_completed: bool,
    /// One-shot: older Android builds set `lan_enabled` when starting the
    /// loopback media server. Cleared once so upgrades do not open 0.0.0.0.
    #[serde(default)]
    pub android_lan_share_migrated: bool,
    /// Last timestamp of binary update check (seconds since epoch). (#69)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_binary_check: Option<i64>,
    /// Auto-check binary updates on app launch. (#69)
    #[serde(default = "default_auto_check_binaries")]
    pub auto_check_binaries: bool,
    /// Backup path for last-known-good binary rollback. (#69)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_backup_path: Option<String>,
    /// Configured stash-box endpoints (StashDB etc). API keys live in vault.
    #[serde(default)]
    pub stashbox_endpoints: Vec<StashBoxEndpoint>,
    /// Show the "Recommended for you" rail (default true).
    #[serde(default = "default_rec_enabled")]
    pub rec_enabled: bool,
    /// Hide watched scenes from recommendations (default true).
    #[serde(default = "default_rec_hide_watched")]
    pub rec_hide_watched: bool,
    /// Rank matching live rooms in recommendations (Phase 2; default true).
    #[serde(default = "default_rec_include_live")]
    pub rec_include_live: bool,
    /// Rank saved-search/trending matches (Phase 2; default true).
    #[serde(default = "default_rec_include_feed")]
    pub rec_include_feed: bool,
    /// Max recommendation items (default 24).
    #[serde(default = "default_rec_max_items")]
    pub rec_max_items: u32,
    /// Explicit tag boosts for recommendations.
    #[serde(default)]
    pub rec_preferred_tags: Vec<String>,
    /// Explicit performer boosts for recommendations.
    #[serde(default)]
    pub rec_preferred_performers: Vec<String>,
    /// Tags excluded from recommendations.
    #[serde(default)]
    pub rec_excluded_tags: Vec<String>,
    /// Native / in-app notification when a download completes (default true).
    #[serde(default = "default_true")]
    pub notify_download_complete: bool,
    /// Native / in-app notification when a download fails (default true).
    #[serde(default = "default_true")]
    pub notify_download_failed: bool,
    /// Notify when the watchlist poller finds or queues new matches (default true).
    #[serde(default = "default_true")]
    pub notify_saved_search_matches: bool,
    /// Notify when the desktop watch folder auto-imports a file (default true).
    #[serde(default = "default_true")]
    pub notify_watch_import: bool,
    /// Notify when a library scan finishes with additions/updates (default true).
    #[serde(default = "default_true")]
    pub notify_library_scan: bool,
    /// Suppress OS / in-app notifications during a nightly quiet-hours window.
    #[serde(default)]
    pub quiet_hours_enabled: bool,
    /// Quiet hours start (HH:MM local). Default 22:00.
    #[serde(default = "default_quiet_hours_from")]
    pub quiet_hours_from: String,
    /// Quiet hours end (HH:MM local). Default 08:00.
    #[serde(default = "default_quiet_hours_to")]
    pub quiet_hours_to: String,
    /// When quiet hours are active, also skip the watchlist auto-queue poller tick.
    #[serde(default)]
    pub quiet_hours_pause_auto_queue: bool,
    /// Desktop: auto-import new video files under the library (or watch subpath).
    #[serde(default)]
    pub watch_folder_enabled: bool,
    /// Optional path under `library_path` to watch. Empty/None = library root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch_folder_path: Option<String>,
    /// Video extensions to import (lowercase, no dots). Empty = defaults.
    #[serde(default = "default_watch_folder_extensions")]
    pub watch_folder_extensions: Vec<String>,
    /// After a download imports, move/copy into the naming-template path (R19).
    #[serde(default)]
    pub auto_organize_enabled: bool,
    /// Move (default) or copy when auto-organizing.
    #[serde(default)]
    pub auto_organize_mode: AutoOrganizeMode,
    /// Optional organize template; empty/None uses `naming_template`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_organize_template: Option<String>,
    /// Auto-export `.archhive-backup.zip` into `{data_dir}/backups` (R17).
    #[serde(default)]
    pub scheduled_backup_enabled: bool,
    /// Hours between scheduled library DB backups (default 24, clamped 1–168).
    #[serde(default = "default_scheduled_backup_interval_hours")]
    pub scheduled_backup_interval_hours: u32,
    /// Keep the newest N scheduled backups; prune older ones (default 7).
    #[serde(default = "default_scheduled_backup_retention_count")]
    pub scheduled_backup_retention_count: u32,
    /// RFC3339 timestamp of the last successful scheduled backup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduled_backup_last_at: Option<String>,
    /// Media vault: when on, the Vault tab is available and items can be
    /// locked behind biometrics. Off by default; enabling creates the vault
    /// directory but moves nothing until the user vaults a scene.
    #[serde(default)]
    pub vault_enabled: bool,
    /// Minutes of inactivity before the vault re-locks (0 = never auto-lock).
    #[serde(default = "default_vault_auto_lock_mins")]
    pub vault_auto_lock_mins: u32,
    /// Lock the vault when the app goes to the background / loses focus.
    #[serde(default = "default_vault_lock_on_background")]
    pub vault_lock_on_background: bool,
    /// Expose vaulted scenes over the LAN REST API. Off by default: a bearer
    /// token is not a biometric check.
    #[serde(default)]
    pub vault_lan_exposed: bool,
    /// Optional salted SHA-256 hex of the vault PIN (`salt:hash`). When set,
    /// `prepare_vault_unlock` requires the matching PIN before minting a token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_pin_hash: Option<String>,
    /// App Lock (#53 / R11): gate the whole UI behind the vault PIN on cold
    /// start and after returning from background.
    #[serde(default)]
    pub app_lock_enabled: bool,
    /// Minutes in background before App Lock engages (0 = lock immediately).
    #[serde(default = "default_app_lock_timeout_mins")]
    pub app_lock_timeout_mins: u32,
    /// Private mode: blur library / browse thumbnails without locking the app.
    #[serde(default)]
    pub private_mode: bool,
    /// Tags that hide matching library / browse cards (R44). Distinct from
    /// `rec_excluded_tags` (recommendation ranking only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_tags: Vec<String>,
    /// Default library ceiling for SFW / NSFW / Explicit (R31).
    #[serde(default)]
    pub default_max_content_rating: ContentRating,
    /// Auto-record watched live rooms while they are online (R40).
    #[serde(default)]
    pub auto_record_enabled: bool,
    /// Local `HH:MM` window start. Empty means always.
    #[serde(default)]
    pub auto_record_window_start: String,
    /// Local `HH:MM` window end. Empty means always.
    #[serde(default)]
    pub auto_record_window_end: String,
    /// Per-recording cap in seconds (reuses the R27 record clamp).
    #[serde(default = "default_auto_record_max_secs")]
    pub auto_record_max_secs: u32,
    /// Room page URLs to watch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_record_urls: Vec<String>,
    /// Read-only comments master opt-in (R49). Off by default: enabling it
    /// makes browse/scene detail views fetch site comments over the network.
    #[serde(default)]
    pub show_readonly_comments: bool,
    /// Site ids (adapter ids) allowed to serve read-only comments (R49).
    /// Empty = no site opted in, even when `show_readonly_comments` is on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readonly_comment_sites: Vec<String>,
}

/// One read-only site comment (R49). Plain text only — never HTML — so the
/// UI can render it as a text node without any sanitizer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MediaComment {
    pub author: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posted_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub likes: Option<u32>,
}

/// Result of a read-only comments fetch (R49). `supported` is false when the
/// feature is off, the site is not opted in, or the site has no comment
/// source — the UI shows a muted note instead of an empty list. A supported
/// site with no comments returns `supported: true` and an empty list.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MediaCommentsResult {
    #[serde(default)]
    pub comments: Vec<MediaComment>,
    #[serde(default)]
    pub supported: bool,
}

/// Trim, lowercase, drop blanks, dedupe, cap at 32 site ids (R49).
/// Site ids are adapter ids (`pornhub`, `youtube`, …) — lowercase ASCII.
pub fn normalize_comment_sites(sites: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for raw in sites {
        let key = raw.trim().to_ascii_lowercase();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            continue;
        }
        if !seen.insert(key.clone()) {
            continue;
        }
        out.push(key);
        if out.len() >= 32 {
            break;
        }
    }
    out
}

/// True when read-only comments may be fetched for `site_id` (R49):
/// the master switch is on AND the site id is in the per-site opt-in list.
/// Callers must check this before any network fetch so a disabled feature
/// (or a site that never opted in) costs zero requests.
pub fn readonly_comments_enabled(settings: &AppSettings, site_id: &str) -> bool {
    if !settings.show_readonly_comments {
        return false;
    }
    let wanted = site_id.trim().to_ascii_lowercase();
    if wanted.is_empty() {
        return false;
    }
    settings
        .readonly_comment_sites
        .iter()
        .any(|s| s.trim().eq_ignore_ascii_case(&wanted))
}

fn default_auto_record_max_secs() -> u32 {
    30 * 60
}

fn default_phash_threshold() -> u8 {
    10
}

fn default_close_to_tray() -> bool {
    true
}

fn default_minimize_to_tray() -> bool {
    true
}

fn default_tray_hotkey() -> Option<String> {
    Some("Ctrl+Shift+A".to_string())
}

fn default_prefer_mp4() -> bool {
    true
}

fn default_lan_auth_enabled() -> bool {
    true
}

fn default_auto_tag_from_ytdlp() -> bool {
    true
}

fn default_auto_tag_rules() -> Vec<String> {
    vec![r"(?<performer>[a-zA-Z0-9_]+)-\d+".to_string()]
}

fn default_watch_folder_extensions() -> Vec<String> {
    ["mp4", "mkv", "webm", "mov", "avi", "m4v"]
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn default_scheduled_backup_interval_hours() -> u32 {
    24
}

fn default_scheduled_backup_retention_count() -> u32 {
    7
}

fn default_trending_sites() -> Vec<String> {
    vec![
        "pornhub".to_string(),
        "xvideos".to_string(),
        "xhamster".to_string(),
        "youporn".to_string(),
        "xnxx".to_string(),
    ]
}

fn default_download_max_retries() -> u32 {
    2
}

fn default_download_max_concurrent() -> u32 {
    2
}

fn default_rec_enabled() -> bool {
    true
}

fn default_rec_hide_watched() -> bool {
    true
}

fn default_rec_include_live() -> bool {
    true
}

fn default_rec_include_feed() -> bool {
    true
}

fn default_rec_max_items() -> u32 {
    24
}

fn default_vault_auto_lock_mins() -> u32 {
    5
}

fn default_vault_lock_on_background() -> bool {
    true
}

fn default_app_lock_timeout_mins() -> u32 {
    5
}

fn default_auto_check_binaries() -> bool {
    true
}

fn default_download_retry_delay_seconds() -> u32 {
    30
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AppTheme {
    Dark,
    Light,
    System,
    Scheduled,
}

fn default_theme() -> AppTheme {
    AppTheme::Dark
}

fn default_watched_threshold() -> f32 {
    0.9
}

fn default_watch_poll_interval_mins() -> u32 {
    60
}

fn default_auto_advance_next() -> bool {
    false
}

fn default_keep_screen_on() -> bool {
    false
}

fn default_theme_schedule_from() -> String {
    "19:00".to_string()
}

fn default_theme_schedule_to() -> String {
    "07:00".to_string()
}

fn default_quiet_hours_from() -> String {
    "22:00".to_string()
}

fn default_quiet_hours_to() -> String {
    "08:00".to_string()
}

fn default_download_on_wifi_only() -> bool {
    #[cfg(mobile)]
    return true;
    #[cfg(not(mobile))]
    return false;
}

fn default_pause_on_battery_saver() -> bool {
    #[cfg(mobile)]
    return true;
    #[cfg(not(mobile))]
    return false;
}

fn default_data_saver() -> DataSaverMode {
    #[cfg(mobile)]
    return DataSaverMode::OnMetered;
    #[cfg(not(mobile))]
    return DataSaverMode::Off;
}

fn default_thumb_quality() -> ThumbnailQuality {
    ThumbnailQuality::Original
}

impl Default for AppSettings {
    fn default() -> Self {
        #[cfg(mobile)]
        let library_path = String::new();
        #[cfg(not(mobile))]
        let library_path = dirs::video_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default())
            .join("ArcHive")
            .to_string_lossy()
            .to_string();

        #[cfg(mobile)]
        let engine_mode = EngineMode::Local;
        #[cfg(not(mobile))]
        let engine_mode = EngineMode::Local;

        let remote_host = None;

        Self {
            engine_mode,
            library_path,
            naming_template: "{performer}/{title}.{ext}".to_string(),
            naming_template_overrides: HashMap::new(),
            lan_enabled: false,
            lan_port: 8787,
            lan_token: None,
            lan_tokens: Vec::new(),
            remote_host,
            remote_token: None,
            phash_threshold: default_phash_threshold(),
            close_to_tray: default_close_to_tray(),
            minimize_to_tray: default_minimize_to_tray(),
            tray_hotkey: default_tray_hotkey(),
            download_quality: DownloadQuality::default(),
            prefer_mp4: default_prefer_mp4(),
            lan_auth_enabled: default_lan_auth_enabled(),
            auto_tag_rules: default_auto_tag_rules(),
            auto_tag_from_ytdlp: default_auto_tag_from_ytdlp(),
            trending_sites: default_trending_sites(),
            download_max_retries: default_download_max_retries(),
            download_retry_delay_seconds: default_download_retry_delay_seconds(),
            download_max_concurrent: default_download_max_concurrent(),
            download_rate_limit: None,
            theme: default_theme(),
            watched_threshold: default_watched_threshold(),
            watch_poll_interval_mins: default_watch_poll_interval_mins(),
            auto_advance_next: default_auto_advance_next(),
            keep_screen_on: default_keep_screen_on(),
            theme_schedule_from: default_theme_schedule_from(),
            theme_schedule_to: default_theme_schedule_to(),
            download_on_wifi_only: default_download_on_wifi_only(),
            pause_on_battery_saver: default_pause_on_battery_saver(),
            data_saver: default_data_saver(),
            thumb_quality: default_thumb_quality(),
            wizard_completed: false,
            android_lan_share_migrated: false,
            last_binary_check: None,
            auto_check_binaries: default_auto_check_binaries(),
            binary_backup_path: None,
            stashbox_endpoints: default_stashbox_endpoints(),
            rec_enabled: default_rec_enabled(),
            rec_hide_watched: default_rec_hide_watched(),
            rec_include_live: default_rec_include_live(),
            rec_include_feed: default_rec_include_feed(),
            rec_max_items: default_rec_max_items(),
            rec_preferred_tags: Vec::new(),
            rec_preferred_performers: Vec::new(),
            rec_excluded_tags: Vec::new(),
            notify_download_complete: default_true(),
            notify_download_failed: default_true(),
            notify_saved_search_matches: default_true(),
            notify_watch_import: default_true(),
            notify_library_scan: default_true(),
            quiet_hours_enabled: false,
            quiet_hours_from: default_quiet_hours_from(),
            quiet_hours_to: default_quiet_hours_to(),
            quiet_hours_pause_auto_queue: false,
            watch_folder_enabled: false,
            watch_folder_path: None,
            watch_folder_extensions: default_watch_folder_extensions(),
            auto_organize_enabled: false,
            auto_organize_mode: AutoOrganizeMode::default(),
            auto_organize_template: None,
            scheduled_backup_enabled: false,
            scheduled_backup_interval_hours: default_scheduled_backup_interval_hours(),
            scheduled_backup_retention_count: default_scheduled_backup_retention_count(),
            scheduled_backup_last_at: None,
            vault_enabled: false,
            vault_pin_hash: None,
            vault_auto_lock_mins: default_vault_auto_lock_mins(),
            vault_lock_on_background: default_vault_lock_on_background(),
            vault_lan_exposed: false,
            app_lock_enabled: false,
            app_lock_timeout_mins: default_app_lock_timeout_mins(),
            private_mode: false,
            blocked_tags: Vec::new(),
            default_max_content_rating: ContentRating::Nsfw,
            auto_record_enabled: false,
            auto_record_window_start: "00:00".into(),
            auto_record_window_end: "23:59".into(),
            auto_record_max_secs: default_auto_record_max_secs(),
            auto_record_urls: Vec::new(),
            show_readonly_comments: false,
            readonly_comment_sites: Vec::new(),
        }
    }
}

/// Trim, drop blanks, case-insensitive dedupe, cap at 100 (R44).
pub fn normalize_blocked_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for raw in tags {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Unicode lowercasing — must stay aligned with TS `toLowerCase()` in tagBlocklist.ts.
        let key = trimmed.to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        out.push(trimmed.to_string());
        if out.len() >= 100 {
            break;
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanHost {
    pub name: String,
    pub url: String,
    pub ip: String,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateSceneRequest {
    pub title: Option<String>,
    pub performers: Option<Vec<String>>,
    pub tags: Option<Vec<String>>,
    pub rename_file: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_rating: Option<ContentRating>,
    /// `None` leaves `studio_name` unchanged; `Some("")` clears it; otherwise sets trimmed name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchUpdateScenesRequest {
    pub scene_ids: Vec<String>,
    pub performers_add: Option<Vec<String>>,
    pub tags_add: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performers_remove: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags_remove: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PornhubCategoryEntry {
    pub name: String,
    pub slug: String,
    pub orientation: BrowseOrientation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchUpdateScenesResult {
    pub updated: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanResult {
    pub added: u32,
    pub updated: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanProgress {
    pub scanned: u32,
    pub added: u32,
    pub updated: u32,
}

/// Post-download organize mode (R19).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AutoOrganizeMode {
    #[default]
    Move,
    Copy,
}

/// Desktop watch-folder auto-import status (in-memory; not persisted).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchFolderStatus {
    pub enabled: bool,
    pub watching: bool,
    pub watch_path: Option<String>,
    pub last_message: Option<String>,
}

/// Scheduled library DB backup status (R17).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledBackupStatus {
    pub enabled: bool,
    pub interval_hours: u32,
    pub retention_count: u32,
    pub backups_dir: String,
    pub last_at: Option<String>,
    pub last_message: Option<String>,
    pub running: bool,
}

/// Emitted on `library:watch-import` when a file is auto-imported.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchImportEvent {
    pub scene_id: String,
    pub title: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum CollectionType {
    #[default]
    Collection,
    Watchlist,
    Smart,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub collection_type: CollectionType,
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_json: Option<String>,
    pub scene_count: u32,
    /// Up to four member scenes used for the collection cover mosaic.
    #[serde(default)]
    pub cover_thumbs: Vec<CollectionCoverThumb>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionCoverThumb {
    pub scene_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCollectionRequest {
    pub name: String,
    #[serde(default, rename = "type")]
    pub collection_type: CollectionType,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<SceneFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCollectionRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<SceneFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub match_type: String,
    pub hash: String,
    pub scenes: Vec<Scene>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_distance: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeDuplicatesResult {
    pub removed: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportCollectionRequest {
    pub format: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportCollectionResult {
    pub content: String,
    pub filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultScene {
    pub id: String,
    pub title: String,
    pub duration: Option<u32>,
    pub thumb: Option<String>,
    pub file_size: Option<u64>,
    /// Where the file lived before it was vaulted, so a restore can be exact.
    pub original_path: Option<String>,
    pub vaulted_at: Option<String>,
}

/// State of the media vault for the current session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultStatus {
    pub enabled: bool,
    pub unlocked: bool,
    pub item_count: u32,
    pub auto_lock_mins: u32,
    /// Unix seconds at which the session lock expires (None while locked or
    /// when auto-lock is disabled).
    pub expires_at: Option<i64>,
    pub lan_exposed: bool,
    /// Whether the platform can gate unlocks on biometrics/device credential.
    pub biometric_available: bool,
    /// Absolute path of the private vault directory. The frontend uses it to
    /// avoid routing vault media through the LAN listener.
    pub vault_root: Option<String>,
    /// True when a vault PIN is configured (hash present).
    #[serde(default)]
    pub pin_required: bool,
}

/// Result of vaulting one or more scenes (includes Android leftover-delete hints).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultActionResult {
    pub scenes: Vec<Scene>,
    /// True when Android showed (or needs) a system delete-consent dialog.
    #[serde(default)]
    pub pending_delete_consent: bool,
    /// Original paths that may still exist on shared storage after vaulting.
    #[serde(default)]
    pub leftover_paths: Vec<String>,
    /// Short user-facing hint when leftovers / consent remain.
    #[serde(default)]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SceneFilter {
    #[serde(default)]
    pub missing_thumb: bool,
    #[serde(default)]
    pub missing_duration: bool,
    #[serde(default)]
    pub min_duration: Option<u32>,
    #[serde(default)]
    pub max_duration: Option<u32>,
    #[serde(default)]
    pub hash_named: bool,
    #[serde(default)]
    pub hide_watched: bool,
    #[serde(default)]
    pub performer_names: Vec<String>,
    #[serde(default)]
    pub tag_names: Vec<String>,
    #[serde(default)]
    pub min_rating: Option<u8>,
    #[serde(default)]
    pub min_file_size: Option<u64>,
    #[serde(default)]
    pub collection_id: Option<String>,
    /// V2 BodyMatch: only scenes with a performer of this cup size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performer_cup: Option<String>,
    /// V2 BodyMatch: only scenes with a performer of this hair color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performer_hair: Option<String>,
    /// Maximum content rating to include (R31). None means no extra cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_content_rating: Option<ContentRating>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FfmpegStatus {
    pub ffmpeg_available: bool,
    pub ffprobe_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BinaryVersions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ffmpeg_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ffprobe_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ytdlp_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gallery_dl_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryLatestVersions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ytdlp_latest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gallery_dl_latest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ffmpeg_latest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ffprobe_latest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryUpdateResult {
    pub updated: bool,
    pub tool: String,
    pub previous_version: Option<String>,
    pub new_version: Option<String>,
    pub backup_path: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LogEntry {
    pub timestamp: u64,
    pub level: String,
    pub target: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiagnosticsData {
    pub app_version: String,
    pub binary_versions: BinaryVersions,
    pub ffmpeg_status: Option<FfmpegStatus>,
    pub library_stats: Option<LibraryStats>,
    pub lan_enabled: bool,
    pub lan_port: u16,
    pub engine_mode: String,
    pub library_path_set: bool,
    pub cookies_configured: bool,
    pub recent_logs: Vec<LogEntry>,
}

/// LAN API token scope (R28 / suggestions #37).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LanTokenScope {
    Read,
    Admin,
}

/// Labeled LAN bearer token stored in `AppSettings.lan_tokens` (no SQL migration).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanTokenRecord {
    pub id: String,
    pub label: String,
    pub scope: LanTokenScope,
    /// Plaintext secret (same threat model as `lan_token`).
    pub token: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
}

/// Public list row — never includes the secret after create.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanTokenInfo {
    pub id: String,
    pub label: String,
    pub scope: LanTokenScope,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
    /// First 4 chars of the secret for UI identification.
    pub token_prefix: String,
}

/// One-time create response (secret shown once).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanTokenCreated {
    pub info: LanTokenInfo,
    pub token: String,
}

/// One subdirectory entry for the in-app folder picker (mobile fallback
/// where the native dialog plugin cannot pick directories).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirBrowseResponse {
    pub current: String,
    pub parent: Option<String>,
    pub dirs: Vec<DirEntry>,
    pub can_write: bool,
    pub roots: Vec<DirEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClearThumbsResult {
    pub cleared: u64,
}

/// Result of probing an ffmpeg/ffprobe sidecar: distinguishes "not bundled
/// in this build" from "bundled but failed to execute".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidecarProbe {
    pub name: String,
    pub bundled: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchProgress {
    pub scene_id: String,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub watched: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkWatchedRequest {
    pub scene_ids: Vec<String>,
    pub watched: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkWatchedResult {
    pub updated: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSearch {
    pub id: String,
    pub name: String,
    pub site_id: String,
    pub kind: BrowseKind,
    pub slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<BrowseOrientation>,
    /// Sort / filters of the saved listing (site defaults when empty).
    #[serde(default, skip_serializing_if = "BrowseFilters::is_empty")]
    pub filters: BrowseFilters,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<String>,
    pub new_count: u32,
    #[serde(default)]
    pub auto_queue: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveSearchRequest {
    pub name: String,
    pub site_id: String,
    pub kind: BrowseKind,
    pub slug: String,
    #[serde(default)]
    pub orientation: Option<BrowseOrientation>,
    #[serde(default)]
    pub filters: BrowseFilters,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckSavedSearchResult {
    pub search_id: String,
    pub new_items: Vec<MediaItem>,
    pub new_count: u32,
    pub total: usize,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateSavedSearchRequest {
    pub auto_queue: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistPollResult {
    pub checked: u32,
    pub queued: u32,
    pub errors: u32,
    /// New matches found across due auto-queue searches (before queue cap).
    #[serde(default)]
    pub matched: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchPollRun {
    pub finished_at: String,
    pub checked: u32,
    pub queued: u32,
    pub errors: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<WatchPollRun>,
    pub auto_queue_count: u32,
    pub due_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThumbGenResult {
    pub generated: u32,
    pub errors: u32,
}

/// H.264+AAC re-encode preset for Optimize / transcode (R25).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum TranscodePreset {
    #[default]
    #[serde(rename = "720")]
    Height720,
    #[serde(rename = "480")]
    Height480,
}

impl TranscodePreset {
    pub fn max_height(self) -> u32 {
        match self {
            Self::Height720 => 720,
            Self::Height480 => 480,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscodeScenesRequest {
    pub scene_ids: Vec<String>,
    #[serde(default)]
    pub preset: TranscodePreset,
    #[serde(default)]
    pub keep_original: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscodeProgress {
    pub scene_id: String,
    pub index: u32,
    pub total: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fraction: Option<f32>,
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscodeScenesResult {
    pub succeeded: u32,
    pub failed: u32,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DurationProbeResult {
    pub probed: u32,
    pub errors: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrphanSidecar {
    pub path: String,
    pub size: u64,
}

/// One subtitle sidecar / remote caption track (R33). `id` is the language tag.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubtitleTrack {
    pub id: String,
    pub label: String,
    pub language: String,
}

/// Q43: total sidecar thumbnail cache size under the library root.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThumbCacheStats {
    pub file_count: u64,
    pub total_bytes: u64,
}

/// Single-pass orphan list + thumb-cache totals for Settings → Library.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryStorageStats {
    pub orphans: Vec<OrphanSidecar>,
    pub thumb_cache: ThumbCacheStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryStats {
    pub scene_count: u64,
    pub performer_count: u64,
    pub tag_count: u64,
    pub total_size_bytes: u64,
    pub free_space_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyNamingRequest {
    pub scene_ids: Vec<String>,
    #[serde(default)]
    pub template: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyNamingResult {
    pub succeeded: u32,
    pub skipped: u32,
    pub failed: u32,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub mime: Option<String>,
    /// Matched library scene when this file is a known scene path (R26).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilesListResponse {
    pub path: String,
    pub entries: Vec<FileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CookieBackupEntry {
    pub site_id: String,
    pub netscape: String,
}

/// Password-wrapped cookie payload for settings backups (schema 2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedCookieBundle {
    pub kdf: String,
    pub iterations: u32,
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsBackup {
    pub schema_version: u32,
    pub app_version: String,
    pub exported_at: String,
    pub settings: AppSettings,
    /// Legacy schema 1 plaintext cookies. New exports always write an empty list.
    #[serde(default)]
    pub cookies: Vec<CookieBackupEntry>,
    /// Schema 2 password-encrypted cookies. Absent on settings-only / legacy files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_cookies: Option<EncryptedCookieBundle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsBackupImportOptions {
    /// When true, apply `remote_host` / `remote_token` from the backup.
    #[serde(default)]
    pub include_remote_credentials: bool,
    /// Required to decrypt `encrypted_cookies` on schema 2 files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsBackupImportResult {
    pub settings_applied: bool,
    pub cookies_imported: u32,
    pub library_path_skipped: bool,
}

/// Manifest inside an `.archhive-backup.zip` (schema 1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryBackupManifest {
    pub schema_version: u32,
    pub app_version: String,
    pub exported_at: String,
    /// Highest applied migration marker (e.g. `021` for MIGRATION_021).
    pub migration_id: String,
    pub library_path: String,
    pub scene_count: u32,
    pub performer_count: u32,
    pub tag_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryBackupExportResult {
    pub path: String,
    pub manifest: LibraryBackupManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryBackupDryRun {
    pub manifest: LibraryBackupManifest,
    pub current_library_path: String,
    pub library_path_exists: bool,
    pub library_path_needs_remap: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryBackupRestoreOptions {
    /// When set, rewrite `settings.library_path` in the restored DB to this value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_path_remap: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryBackupRestoreResult {
    pub restored: bool,
    pub safety_copy_path: String,
    pub library_path_remapped: bool,
    pub manifest: LibraryBackupManifest,
}

/// Readable JSON export of library metadata (not a full DB restore).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryMetadataExport {
    pub schema_version: u32,
    pub app_version: String,
    pub exported_at: String,
    pub scenes: Vec<Scene>,
    pub performers: Vec<Performer>,
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergePerformersResult {
    pub keep_id: String,
    pub removed_id: String,
    pub scenes_reassigned: u32,
}

/// One configured stash-box endpoint (StashDB, FansDB, JAVStash, …).
/// The API key is stored in the encrypted vault, never in settings JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashBoxEndpoint {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    /// True when a vault API key is stored for this endpoint.
    #[serde(default)]
    pub has_key: bool,
}

/// Pre-configured StashDB endpoint so setup is just "paste API key".
/// Stable id `stashdb` keeps the vault key (`stashbox:stashdb`) stable.
pub fn default_stashbox_endpoints() -> Vec<StashBoxEndpoint> {
    vec![StashBoxEndpoint {
        id: "stashdb".to_string(),
        name: "StashDB".to_string(),
        endpoint: crate::metadata::stashbox::STASHDB_ENDPOINT.to_string(),
        has_key: false,
    }]
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StashPerformerRef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stash_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StashTagRef {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StashStudioRef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stash_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// One StashDB scene candidate returned by fingerprint / title search.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StashSceneMatch {
    pub stash_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio: Option<StashStudioRef>,
    #[serde(default)]
    pub performers: Vec<StashPerformerRef>,
    #[serde(default)]
    pub tags: Vec<StashTagRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    /// Which endpoint returned this match (endpoint id).
    #[serde(default)]
    pub endpoint_id: String,
}

/// One StashDB performer candidate.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StashPerformerMatch {
    pub stash_id: String,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default)]
    pub endpoint_id: String,
}

/// Fields the user chose to apply from a StashDB match.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ApplyStashMatchRequest {
    pub scene_id: String,
    pub endpoint_id: String,
    pub stash_id: String,
    #[serde(default = "default_true")]
    pub apply_title: bool,
    #[serde(default = "default_true")]
    pub apply_date: bool,
    #[serde(default = "default_true")]
    pub apply_studio: bool,
    #[serde(default = "default_true")]
    pub apply_performers: bool,
    #[serde(default = "default_true")]
    pub apply_tags: bool,
    #[serde(default)]
    pub apply_image_as_thumb: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitFingerprintsResult {
    pub submitted: u32,
    pub endpoint_id: String,
}

/// Batch Identify payload: enrichable scenes + total count for the banner.
/// `hashes_missing` counts scenes with a file on disk but no matchable
/// fingerprints yet — the banner offers to compute them first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnenrichedScenesResult {
    pub scenes: Vec<Scene>,
    pub total: u32,
    pub hashes_missing: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RehashResult {
    pub rehashed: u32,
    pub errors: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_collection_request_accepts_type_field() {
        // Frontend + LAN send `{ name, type: "watchlist", ... }`.
        let req: CreateCollectionRequest =
            serde_json::from_value(serde_json::json!({ "name": "x", "type": "watchlist" }))
                .expect("parses");
        assert_eq!(req.collection_type, CollectionType::Watchlist);
        let req: CreateCollectionRequest =
            serde_json::from_value(serde_json::json!({ "name": "x", "type": "smart" }))
                .expect("parses");
        assert_eq!(req.collection_type, CollectionType::Smart);
        // Missing type defaults to plain collection (back-compat).
        let req: CreateCollectionRequest =
            serde_json::from_value(serde_json::json!({ "name": "x" })).expect("parses");
        assert_eq!(req.collection_type, CollectionType::Collection);
    }

    #[test]
    fn blocked_tags_default_omits_empty_and_round_trips() {
        let defaults = AppSettings::default();
        let mut v = serde_json::to_value(&defaults).expect("serialize");
        assert!(
            v.get("blocked_tags").is_none(),
            "empty blocked_tags should skip serialize"
        );
        // Simulate older settings JSON that never had the key.
        if let serde_json::Value::Object(ref mut map) = v {
            map.remove("blocked_tags");
        }
        let parsed: AppSettings = serde_json::from_value(v).expect("deserialize without key");
        assert!(parsed.blocked_tags.is_empty());

        let mut with_tag = AppSettings::default();
        with_tag.blocked_tags = vec!["compilation".into()];
        let again: AppSettings =
            serde_json::from_value(serde_json::to_value(&with_tag).expect("ser")).expect("de");
        assert_eq!(again.blocked_tags, vec!["compilation".to_string()]);
    }

    #[test]
    fn normalize_blocked_tags_trims_dedupes_and_caps() {
        let input = vec![
            "  Comp ".into(),
            "comp".into(),
            "".into(),
            "  ".into(),
            "Solo".into(),
        ];
        let out = normalize_blocked_tags(&input);
        assert_eq!(out, vec!["Comp".to_string(), "Solo".to_string()]);

        let many: Vec<String> = (0..120).map(|i| format!("tag{i}")).collect();
        assert_eq!(normalize_blocked_tags(&many).len(), 100);
    }

    #[test]
    fn readonly_comments_default_off_and_old_settings_parse() {
        let defaults = AppSettings::default();
        assert!(!defaults.show_readonly_comments);
        assert!(defaults.readonly_comment_sites.is_empty());

        // Older settings JSON without the R49 keys still parses (no migration).
        let mut v = serde_json::to_value(&defaults).expect("serialize");
        if let serde_json::Value::Object(ref mut map) = v {
            map.remove("show_readonly_comments");
            map.remove("readonly_comment_sites");
        }
        let parsed: AppSettings = serde_json::from_value(v).expect("deserialize without keys");
        assert!(!parsed.show_readonly_comments);
        assert!(parsed.readonly_comment_sites.is_empty());

        // Empty site list is omitted on serialize (keeps settings diffs small).
        let v = serde_json::to_value(&defaults).expect("serialize");
        assert!(v.get("readonly_comment_sites").is_none());
    }

    #[test]
    fn normalize_comment_sites_trims_lowercases_dedupes_and_filters() {
        let input = vec![
            " Pornhub ".into(),
            "PORNHUB".into(),
            "".into(),
            "you tube".into(),
            "../evil".into(),
            "youtube".into(),
        ];
        assert_eq!(
            normalize_comment_sites(&input),
            vec!["pornhub".to_string(), "youtube".to_string()]
        );

        let many: Vec<String> = (0..40).map(|i| format!("site{i}")).collect();
        assert_eq!(normalize_comment_sites(&many).len(), 32);
    }

    #[test]
    fn readonly_comments_gate_needs_both_switch_and_site() {
        let mut settings = AppSettings::default();
        // Master switch off → nothing, even for a listed site.
        settings.readonly_comment_sites = vec!["pornhub".into()];
        assert!(!readonly_comments_enabled(&settings, "pornhub"));

        // Switch on but site not listed → nothing.
        settings.show_readonly_comments = true;
        assert!(!readonly_comments_enabled(&settings, "youtube"));
        assert!(!readonly_comments_enabled(&settings, ""));

        // Both on → allowed, case-insensitively.
        assert!(readonly_comments_enabled(&settings, "Pornhub"));
        assert!(readonly_comments_enabled(&settings, " PORNHUB "));
    }

    #[test]
    fn media_comments_result_defaults_to_unsupported_empty() {
        let result: MediaCommentsResult =
            serde_json::from_value(serde_json::json!({})).expect("parses");
        assert!(!result.supported);
        assert!(result.comments.is_empty());
    }
}
