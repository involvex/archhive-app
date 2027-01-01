export type BrowseKind =
  "tag" | "model" | "channel" | "search" | "video" | "category" | "livestream";

export type BrowseOrientation = "straight" | "gay" | "lesbian" | "transgender";

export interface MediaItem {
  id: string;
  title: string;
  url: string;
  thumbnail?: string;
  duration?: number;
  site_id: string;
  performers: string[];
  tags: string[];
  description?: string;
  channel?: string;
  is_live?: boolean;
  viewers?: number;
  age?: number;
  gender?: string;
  stream_url?: string;
  embed_url?: string;
  /** True when the listing marks the video private, locked, or otherwise unplayable. */
  locked?: boolean;
}

export interface BrowsePage {
  items: MediaItem[];
  page: number;
  has_more: boolean;
  total?: number;
  from_cache?: boolean;
  cache_age_secs?: number;
}

export interface SiteInfo {
  id: string;
  display_name: string;
  base_url: string;
  supported_kinds: BrowseKind[];
  requires_cookies: boolean;
  /** Sort / filter / category support (absent for static catalog entries). */
  browse_options?: BrowseOptions;
}

/** Mirrors `models::FilterOption`. */
export interface FilterOption {
  id: string;
  label: string;
}

/** Mirrors `models::BrowseOptions`. */
export interface BrowseOptions {
  sorts: FilterOption[];
  periods: FilterOption[];
  durations: FilterOption[];
  qualities: FilterOption[];
  /** Browse kinds the filters apply to. */
  filter_kinds: BrowseKind[];
  has_categories: boolean;
  /** Tags one URL can intersect exactly (a slug of `a,b`); 0 = word search only. */
  combine_tags?: number;
  /** Index sections loaded one at a time (e.g. XVIDEOS letters 0-9, A–Z). */
  category_groups?: FilterOption[];
  /** Results can require / exclude categories (BrowseFilters.include/exclude). */
  include_exclude?: boolean;
  /** Category listings can be narrowed to one tag (BrowseFilters.tag). */
  category_tag_filter?: boolean;
  /** Most required categories (`include`); 0 / omitted = no limit. */
  max_include?: number;
  /** Most excluded categories (`exclude`); 0 / omitted = no limit. */
  max_exclude?: number;
  /** Kinds whose listings take only `exclude`, not `include`. */
  exclude_only_kinds?: BrowseKind[];
}

/** Mirrors `models::BrowseFilters`: option ids, omitted = site default. */
export interface BrowseFilters {
  sort?: string;
  period?: string;
  duration?: string;
  quality?: string;
  /** Comma-separated category slugs results must have. */
  include?: string;
  /** Comma-separated category slugs to leave out. */
  exclude?: string;
  /** One tag narrowing a category listing (ThisVid `?tag=`). */
  tag?: string;
  /** ISO country code for Stripchat livestream listings (`modelsCountry`). */
  country?: string;
}

/** Mirrors `models::SiteCategory`. */
export interface SiteCategory {
  name: string;
  slug: string;
  kind: BrowseKind;
  thumbnail?: string;
  count?: number;
}

export type DownloadStatus =
  "pending" | "active" | "paused" | "waiting_for_wifi" | "completed" | "failed" | "cancelled";

export interface BulkImportResult {
  queued: number;
  expanded: number;
  skipped: number;
}

export interface PendingDownloadNotification {
  action: string;
  jobIds: string;
  openDownloads: boolean;
}

export interface DownloadJob {
  id: string;
  url: string;
  adapter: string;
  status: DownloadStatus;
  progress: number;
  output_path?: string;
  error?: string;
  title?: string;
  created_at: string;
  retry_count?: number;
  last_retry_at?: string;
  /** Persisted queue rank (lower starts first). */
  sort_order?: number;
  /**
   * RFC3339 UTC instant after which a pending job may start (R32).
   * Absent when the job is eligible immediately.
   */
  start_after?: string | null;
  /**
   * 1-based position in the active queue (pending + active jobs ahead of this
   * one, plus one). `null` when the backend hasn't computed it yet — e.g. the
   * job was just created and the queue snapshot hasn't arrived. Mobile shows
   * this as "#N in queue" so users know how long they'll wait.
   */
  queue_position?: number | null;
}

/** Mirrors `models::MediaComment` (R49). Plain text only — never HTML. */
export interface MediaComment {
  author: string;
  text: string;
  posted_at?: string;
  likes?: number;
}

/** Mirrors `models::MediaCommentsResult` (R49). */
export interface MediaCommentsResult {
  comments: MediaComment[];
  /** False when the feature/site is not opted in or unsupported. */
  supported: boolean;
}

/** Mirrors `models::SubtitleTrack` (R33). */
export interface SubtitleTrack {
  id: string;
  label: string;
  language: string;
}

/** R34: MediaStore export of an on-device scene. */
export interface SaveToGalleryResult {
  uri: string;
  display_name: string;
}

export interface Scene {
  id: string;
  title: string;
  path?: string;
  duration?: number;
  thumb?: string;
  source_url?: string;
  studio_id?: string;
  studio_name?: string;
  date?: string;
  rating?: number;
  performers: string[];
  tags: string[];
  channel?: string;
  phash?: string;
  oshash?: string;
  file_size?: number;
  notes?: string;
  width?: number;
  height?: number;
  /** StashDB scene id (set by Enrich). */
  stash_id?: string;
  /** Last StashDB enrichment timestamp (RFC3339). */
  stashdb_updated_at?: string;
  /** SFW / NSFW / Explicit (R31). */
  content_rating?: ContentRating;
}

export type ContentRating = "sfw" | "nsfw" | "explicit";

export interface UpdateSceneRequest {
  title?: string;
  performers?: string[];
  tags?: string[];
  rename_file?: boolean;
  notes?: string;
  rating?: number;
  content_rating?: ContentRating;
  /** Omit to leave unchanged; empty string clears; otherwise sets the studio name. */
  studio_name?: string;
}

export interface BatchUpdateScenesRequest {
  scene_ids: string[];
  performers_add?: string[];
  tags_add?: string[];
  performers_remove?: string[];
  tags_remove?: string[];
}

export interface BatchUpdateScenesResult {
  updated: number;
}

export interface PornhubCategoryEntry {
  name: string;
  slug: string;
  orientation: BrowseOrientation;
  category_id?: number;
  video_count?: number;
}

export interface Studio {
  id: string;
  name: string;
  url?: string;
  scene_count: number;
}

export interface Performer {
  id: string;
  name: string;
  aliases: string[];
  image?: string;
  favorite: boolean;
  /** V2 BodyMatch cup size (A,B,C,D,DD,F,G,H+,big-tits,huge-tits). */
  cup_size?: string;
  /** V2 BodyMatch hair color (blonde,brunette,black,red,auburn). */
  hair_color?: string;
  /** StashDB performer id (set by Enrich). */
  stash_id?: string;
  scene_count: number;
}

export interface Tag {
  id: string;
  name: string;
  parent_id?: string;
  scene_count: number;
}

export type EngineMode = "local" | "remote_lan" | "standalone";

export type SceneSort = "newest" | "name" | "downloaded";

export type DownloadQuality = "best" | "1080" | "720" | "480";

export type DataSaverMode = "off" | "on_metered" | "always";
export type ThumbnailQuality = "original" | "low" | "medium" | "high";

export type AppTheme = "dark" | "light" | "system" | "scheduled";

export type LanTokenScope = "read" | "admin";

export interface LanTokenInfo {
  id: string;
  label: string;
  scope: LanTokenScope;
  created_at: string;
  revoked_at?: string | null;
  token_prefix: string;
}

export interface LanTokenCreated {
  info: LanTokenInfo;
  token: string;
}

export interface AppSettings {
  engine_mode: EngineMode;
  library_path: string;
  naming_template: string;
  /** Optional per-site (adapter id) naming templates. Missing/blank → naming_template. */
  naming_template_overrides?: Record<string, string>;
  lan_enabled: boolean;
  lan_port: number;
  lan_token?: string;
  /** Extra labeled LAN API tokens (R28). Secrets omitted after create. */
  lan_tokens?: LanTokenInfo[];
  remote_host?: string;
  remote_token?: string;
  phash_threshold?: number;
  close_to_tray?: boolean;
  minimize_to_tray?: boolean;
  tray_hotkey?: string;
  download_quality?: DownloadQuality;
  prefer_mp4?: boolean;
  lan_auth_enabled?: boolean;
  /** Cleared once on Android so stale loopback `lan_enabled` does not open 0.0.0.0. */
  android_lan_share_migrated?: boolean;
  auto_tag_rules?: string[];
  /** Merge yt-dlp dump-json tags/categories into scenes on download complete. */
  auto_tag_from_ytdlp?: boolean;
  trending_sites?: string[];
  download_max_retries?: number;
  download_retry_delay_seconds?: number;
  /** Max parallel download jobs (1–4). */
  download_max_concurrent?: number;
  /** Global yt-dlp `--limit-rate` token (e.g. `500K`, `2M`). Empty = unlimited. */
  download_rate_limit?: string | null;
  theme?: AppTheme;
  watched_threshold?: number;
  watch_poll_interval_mins?: number;
  /** Auto-advance to next scene in playlist when playback ends (#24). */
  auto_advance_next?: boolean;
  /** Hold a screen wake lock while the player is open (Q33). */
  keep_screen_on?: boolean;
  /** Dark schedule start time HH:MM (e.g. "19:00"). (#29) */
  theme_schedule_from?: string;
  /** Light schedule start time HH:MM (e.g. "07:00"). (#29) */
  theme_schedule_to?: string;
  /** Download only on Wi-Fi (default ON on mobile). (#45) */
  download_on_wifi_only?: boolean;
  /** Pause downloads when battery saver is active (default ON on mobile). (#45) */
  pause_on_battery_saver?: boolean;
  /** Cap download height on metered / always. */
  data_saver?: DataSaverMode;
  /** Thumbnail quality for library grid (default original). (#49) */
  thumb_quality?: ThumbnailQuality;
  /** Has the first-run wizard been completed? (#73) */
  wizard_completed?: boolean;
  /** Last binary update check (seconds since epoch). (#69) */
  last_binary_check?: number;
  /** Auto-check binary updates on app launch. (#69) */
  auto_check_binaries?: boolean;
  /** Stash-box endpoints (API keys stay in the encrypted vault). */
  stashbox_endpoints?: StashBoxEndpoint[];
  /** Show the "Recommended for you" rail (default true). */
  rec_enabled?: boolean;
  /** Hide watched scenes from recommendations (default true). */
  rec_hide_watched?: boolean;
  /** Rank matching live rooms in recommendations (Phase 2; default true). */
  rec_include_live?: boolean;
  /** Rank saved-search/trending matches in recommendations (Phase 2; default true). */
  rec_include_feed?: boolean;
  /** Max recommendation items (default 24). */
  rec_max_items?: number;
  /** Explicit tag boosts for recommendations. */
  rec_preferred_tags?: string[];
  /** Explicit performer boosts for recommendations. */
  rec_preferred_performers?: string[];
  /** Tags excluded from recommendations. */
  rec_excluded_tags?: string[];
  /** Notify when a download completes (default true). */
  notify_download_complete?: boolean;
  /** Notify when a download fails (default true). */
  notify_download_failed?: boolean;
  /** Notify when the watchlist poller finds matches (default true). */
  notify_saved_search_matches?: boolean;
  /** Notify when the desktop watch folder auto-imports a file (default true). */
  notify_watch_import?: boolean;
  /** Notify when a library scan finishes with additions/updates (default true). */
  notify_library_scan?: boolean;
  /** Suppress notifications during a nightly quiet-hours window. */
  quiet_hours_enabled?: boolean;
  /** Quiet hours start HH:MM (default 22:00). */
  quiet_hours_from?: string;
  /** Quiet hours end HH:MM (default 08:00). */
  quiet_hours_to?: string;
  /** Skip watchlist auto-queue poller ticks during quiet hours. */
  quiet_hours_pause_auto_queue?: boolean;
  /** Desktop: auto-import new videos under the library (or watch subpath). */
  watch_folder_enabled?: boolean;
  /** Optional path under library_path. Empty = library root. */
  watch_folder_path?: string | null;
  /** Video extensions without dots (default mp4/mkv/webm/mov/avi/m4v). */
  watch_folder_extensions?: string[];
  /** After download import, move/copy into the naming-template path (R19). */
  auto_organize_enabled?: boolean;
  /** Move (default) or copy when auto-organizing. */
  auto_organize_mode?: AutoOrganizeMode;
  /** Optional organize template; empty/null uses naming_template. */
  auto_organize_template?: string | null;
  /** Media vault: enables the Vault tab + biometric lock. Off by default. */
  vault_enabled?: boolean;
  /** Minutes of inactivity before the vault re-locks (0 = never). */
  vault_auto_lock_mins?: number;
  /** Lock the vault when the app goes to the background. */
  vault_lock_on_background?: boolean;
  /** Expose vaulted media over the LAN REST API (default false). */
  vault_lan_exposed?: boolean;
  /** Present when a vault PIN is configured (hash only; never the PIN). */
  vault_pin_hash?: string;
  /** App Lock: PIN gate on cold start / return from background (R11). */
  app_lock_enabled?: boolean;
  /** Minutes in background before App Lock engages (0 = immediate). */
  app_lock_timeout_mins?: number;
  /** Private mode: blur thumbnails without locking the app (R11). */
  private_mode?: boolean;
  /** Tags that hide matching library / browse cards (R44). */
  blocked_tags?: string[];
  /** Default library ceiling for SFW / NSFW / Explicit (R31). */
  default_max_content_rating?: ContentRating;
  auto_record_enabled?: boolean;
  auto_record_window_start?: string;
  auto_record_window_end?: string;
  auto_record_max_secs?: number;
  auto_record_urls?: string[];
  /** Read-only comments master opt-in (R49). Off by default. */
  show_readonly_comments?: boolean;
  /** Site ids opted in to read-only comments (R49). Empty = none. */
  readonly_comment_sites?: string[];
  /** Auto-export library DB backups into `{data_dir}/backups` (R17). */
  scheduled_backup_enabled?: boolean;
  /** Hours between scheduled backups (default 24, clamped 1–168). */
  scheduled_backup_interval_hours?: number;
  /** Keep the newest N scheduled backups (default 7, clamped 1–50). */
  scheduled_backup_retention_count?: number;
  /** RFC3339 timestamp of the last successful scheduled backup. */
  scheduled_backup_last_at?: string | null;
}

/** Post-download organize mode (R19). */
export type AutoOrganizeMode = "move" | "copy";

/** Desktop watch-folder auto-import status (in-memory on the host). */
export interface WatchFolderStatus {
  enabled: boolean;
  watching: boolean;
  watch_path?: string | null;
  last_message?: string | null;
}

/** Scheduled library DB backup status (R17). */
export interface ScheduledBackupStatus {
  enabled: boolean;
  interval_hours: number;
  retention_count: number;
  backups_dir: string;
  last_at?: string | null;
  last_message?: string | null;
  running: boolean;
}

/** Payload for `library:watch-import` when a file is auto-imported. */
export interface WatchImportEvent {
  scene_id: string;
  title: string;
  path: string;
}

/** A scene held in the vault. Carries no playable path - stream via the app. */
export interface VaultScene {
  id: string;
  title: string;
  duration?: number;
  thumb?: string;
  file_size?: number;
  original_path?: string;
  vaulted_at?: string;
}

export interface VaultStatus {
  enabled: boolean;
  unlocked: boolean;
  item_count: number;
  auto_lock_mins: number;
  /** Unix seconds when the session lock expires (null while locked). */
  expires_at?: number;
  lan_exposed: boolean;
  biometric_available: boolean;
  /** Absolute private vault directory (backend-owned). */
  vault_root?: string;
  /** True when a vault PIN hash is configured. */
  pin_required?: boolean;
}

/** Result of vaulting one or more scenes (Android leftover-delete hints). */
export interface VaultActionResult {
  scenes: Scene[];
  pending_delete_consent?: boolean;
  leftover_paths?: string[];
  warning?: string;
}

/** CamGirlFinder model profile (Explore detail). */
export interface CamgirlfinderPerson {
  person: number;
  faces: number;
  seen?: string;
  first_seen?: string;
  last_seen?: string;
  face_image?: string;
  full_image?: string;
}

export interface CamgirlfinderProfile {
  name: string;
  platform: string;
  gender: string;
  first_seen?: string;
  last_seen?: string;
  profile_url?: string;
  external_profile: string;
  playable_url?: string;
  persons: CamgirlfinderPerson[];
  schedule?: number[][];
}

export interface MergeDuplicatesResult {
  removed: number;
}

export interface DuplicateGroup {
  match_type: string;
  hash: string;
  scenes: Scene[];
  max_distance?: number;
}

export interface CookieSiteInfo {
  site_id: string;
  updated_at: string;
}

/** Mirrors `cookie_login::CookieLoginResult` (src-tauri/src/cookie_login.rs). */
export interface CookieLoginResult {
  site_id: string;
  /** Netscape cookie file captured by the in-app login browser. */
  netscape: string;
  count: number;
}

/** Android in-app cookie harvest result (see `catch_login_cookies`). */
export interface CookieHarvest {
  site_id: string;
  /** "k=v; k2=v2" cookie header (non-HttpOnly cookies of the session domain). */
  cookie_header: string;
  /** Host of the login page; used as the Netscape cookie domain. */
  domain: string;
}

/**
 * State of the Android in-app login window.
 *
 * `"pending"` means the window is still open — keep polling. Everything else is
 * terminal (`"harvest"` carries the jar; `"cancelled"`/`"timeout"` save nothing).
 */
export type CookieHarvestState = "pending" | "harvest" | "cancelled" | "timeout";

/** One poll of the in-app login window. */
export interface CookieHarvestPoll {
  state: CookieHarvestState;
  /** Only set when `state === "harvest"`. */
  harvest: CookieHarvest | null;
}

/** Availability of the Termux RUN_COMMAND bridge (custom fork). */
export interface TermuxStatus {
  installed: boolean;
  permission_granted: boolean;
  available: boolean;
  message: string;
}

export interface HealthResponse {
  status: string;
  version: string;
  auth_required?: boolean;
  lan?: boolean;
  /** True for the phone's 127.0.0.1-only on-device server (not a LAN host). */
  loopback?: boolean;
  library_path?: string;
  lan_url?: string;
}

export interface FileEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size?: number;
  mime?: string;
  /** Matched library scene when this file is a known scene path (R26). */
  scene_id?: string;
}

export interface ApplyNamingRequest {
  scene_ids: string[];
  template?: string | null;
}

export interface ApplyNamingResult {
  succeeded: number;
  skipped: number;
  failed: number;
  errors: string[];
}

export interface FilesListResponse {
  path: string;
  entries: FileEntry[];
}

export interface LanHost {
  name: string;
  url: string;
  ip: string;
  port: number;
}

export interface SceneFilter {
  missing_thumb?: boolean;
  missing_duration?: boolean;
  min_duration?: number;
  max_duration?: number;
  hash_named?: boolean;
  hide_watched?: boolean;
  performer_names?: string[];
  tag_names?: string[];
  min_rating?: number;
  min_file_size?: number;
  collection_id?: string;
  /** V2 BodyMatch: scenes with a performer of this cup size. */
  performer_cup?: string;
  /** V2 BodyMatch: scenes with a performer of this hair color. */
  performer_hair?: string;
  /** Maximum content rating to include (R31). */
  max_content_rating?: ContentRating;
}

export type CollectionType = "collection" | "watchlist" | "smart";

export interface Collection {
  id: string;
  name: string;
  type: CollectionType;
  description?: string;
  filter_json?: string;
  filter?: SceneFilter;
  scene_count: number;
  /** Up to four member scenes used for the cover mosaic. */
  cover_thumbs?: { scene_id: string; thumb?: string }[];
  created_at: string;
  updated_at: string;
}

export interface CreateCollectionRequest {
  name: string;
  type?: CollectionType;
  description?: string;
  filter?: SceneFilter;
}

export interface UpdateCollectionRequest {
  name?: string;
  description?: string;
  filter?: SceneFilter;
}

export interface ExportCollectionResult {
  content: string;
  filename: string;
}

export interface FfmpegStatus {
  ffmpeg_available: boolean;
  ffprobe_available: boolean;
}

export interface BinaryVersions {
  ffmpeg_version?: string;
  ffprobe_version?: string;
  ytdlp_version?: string;
  gallery_dl_version?: string;
}

export interface BinaryLatestVersions {
  ytdlp_latest?: string;
  gallery_dl_latest?: string;
  ffmpeg_latest?: string;
  ffprobe_latest?: string;
}

export interface BinaryUpdateResult {
  updated: boolean;
  tool: string;
  previous_version?: string;
  new_version?: string;
  backup_path?: string;
  message: string;
}

export interface DirEntry {
  name: string;
  path: string;
}

export interface DirBrowseResponse {
  current: string;
  parent: string | null;
  dirs: DirEntry[];
  can_write: boolean;
  roots: DirEntry[];
}

export interface ClearThumbsResult {
  cleared: number;
}

/** Q43: thumbnail sidecar cache totals (mirrors Rust ThumbCacheStats). */
export interface ThumbCacheStats {
  file_count: number;
  total_bytes: number;
}

/** Single-pass orphan + thumb-cache scan (mirrors Rust LibraryStorageStats). */
export interface LibraryStorageStats {
  orphans: OrphanSidecar[];
  thumb_cache: ThumbCacheStats;
}

export interface SidecarProbe {
  name: string;
  bundled: boolean;
  detail: string;
}

export interface WatchProgress {
  scene_id: string;
  position_secs: number;
  duration_secs: number;
  watched: boolean;
  updated_at: string;
}

export interface MarkWatchedResult {
  updated: number;
}

export interface SavedSearch {
  id: string;
  name: string;
  site_id: string;
  kind: BrowseKind;
  slug: string;
  orientation?: BrowseOrientation;
  /** Sort / filters of the saved listing (omitted = site defaults). */
  filters?: BrowseFilters;
  last_checked_at?: string;
  new_count: number;
  auto_queue: boolean;
  created_at: string;
}

export interface WatchlistPollResult {
  checked: number;
  queued: number;
  errors: number;
  /** New matches found before the per-search queue cap. */
  matched?: number;
}

export interface WatchPollRun {
  finished_at: string;
  checked: number;
  queued: number;
  errors: number;
}

export interface WatchlistStatus {
  last_run?: WatchPollRun;
  auto_queue_count: number;
  due_count: number;
}

export interface CheckSavedSearchResult {
  search_id: string;
  new_items: MediaItem[];
  new_count: number;
  total: number;
  checked_at: string;
}

export interface ThumbGenResult {
  generated: number;
  errors: number;
}

export type TranscodePreset = "720" | "480";

export interface TranscodeScenesRequest {
  scene_ids: string[];
  preset?: TranscodePreset;
  keep_original?: boolean;
}

export interface TranscodeProgress {
  scene_id: string;
  index: number;
  total: number;
  fraction?: number;
  phase: string;
  message?: string;
}

export interface TranscodeScenesResult {
  succeeded: number;
  failed: number;
  errors: string[];
}

export interface DurationProbeResult {
  probed: number;
  errors: number;
}

export interface OrphanSidecar {
  path: string;
  size: number;
}

export interface LibraryStats {
  scene_count: number;
  performer_count: number;
  tag_count: number;
  total_size_bytes: number;
  free_space_bytes: number;
}

export interface LogEntry {
  timestamp: number;
  level: string;
  target: string;
  message: string;
}

export interface DiagnosticsData {
  app_version: string;
  binary_versions: BinaryVersions;
  ffmpeg_status: FfmpegStatus | null;
  library_stats: LibraryStats | null;
  lan_enabled: boolean;
  lan_port: number;
  engine_mode: string;
  library_path_set: boolean;
  cookies_configured: boolean;
  recent_logs: LogEntry[];
}

export interface CookieBackupEntry {
  site_id: string;
  netscape: string;
}

export interface EncryptedCookieBundle {
  kdf: string;
  iterations: number;
  salt: string;
  nonce: string;
  ciphertext: string;
}

export interface SettingsBackup {
  schema_version: number;
  app_version: string;
  exported_at: string;
  settings: AppSettings;
  cookies: CookieBackupEntry[];
  encrypted_cookies?: EncryptedCookieBundle | null;
}

export interface SettingsBackupImportOptions {
  include_remote_credentials?: boolean;
  password?: string;
}

export interface SettingsBackupImportResult {
  settings_applied: boolean;
  cookies_imported: number;
  library_path_skipped: boolean;
}

export interface LibraryBackupManifest {
  schema_version: number;
  app_version: string;
  exported_at: string;
  migration_id: string;
  library_path: string;
  scene_count: number;
  performer_count: number;
  tag_count: number;
}

export interface LibraryBackupExportResult {
  path: string;
  manifest: LibraryBackupManifest;
}

export interface LibraryBackupDryRun {
  manifest: LibraryBackupManifest;
  current_library_path: string;
  library_path_exists: boolean;
  library_path_needs_remap: boolean;
}

export interface LibraryBackupRestoreOptions {
  library_path_remap?: string | null;
}

export interface LibraryBackupRestoreResult {
  restored: boolean;
  safety_copy_path: string;
  library_path_remapped: boolean;
  manifest: LibraryBackupManifest;
}

export interface LibraryMetadataExport {
  schema_version: number;
  app_version: string;
  exported_at: string;
  scenes: Scene[];
  performers: Performer[];
  tags: Tag[];
}

export interface MergePerformersResult {
  keep_id: string;
  removed_id: string;
  scenes_reassigned: number;
}

/** One stash-box endpoint (StashDB, FansDB, …). Key lives in vault. */
export interface StashBoxEndpoint {
  id: string;
  name: string;
  endpoint: string;
  has_key?: boolean;
}

export interface StashPerformerRef {
  name: string;
  stash_id?: string;
  image?: string;
}

export interface StashTagRef {
  name: string;
}

export interface StashStudioRef {
  name: string;
  stash_id?: string;
  image?: string;
}

/** One StashDB scene candidate. */
export interface StashSceneMatch {
  stash_id: string;
  title: string;
  date?: string;
  details?: string;
  studio?: StashStudioRef;
  performers: StashPerformerRef[];
  tags: StashTagRef[];
  image?: string;
  duration?: number;
  endpoint_id: string;
}

export interface StashPerformerMatch {
  stash_id: string;
  name: string;
  aliases: string[];
  image?: string;
  endpoint_id: string;
}

/** Field groups the user chose to apply from a StashDB match. */
export interface ApplyStashMatchRequest {
  scene_id: string;
  endpoint_id: string;
  stash_id: string;
  apply_title?: boolean;
  apply_date?: boolean;
  apply_studio?: boolean;
  apply_performers?: boolean;
  apply_tags?: boolean;
  apply_image_as_thumb?: boolean;
}

export interface SubmitFingerprintsResult {
  submitted: number;
  endpoint_id: string;
}

/** Batch Identify payload: enrichable scenes + total count. */
export interface UnenrichedScenesResult {
  scenes: Scene[];
  total: number;
  /** Scenes with a file but no matchable fingerprints yet (need rehash). */
  hashes_missing: number;
}

export interface RehashResult {
  rehashed: number;
  errors: number;
}
