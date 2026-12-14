import { useCallback, useEffect, useRef, useState } from "react";
import type { MediaItem, Scene } from "@/lib/types";
import { cn } from "@/lib/utils";
import { getAppRuntime } from "@/lib/runtime";
import { sceneStoryboardUrl } from "@/lib/mediaUrl";
import { useSettingsStore } from "@/lib/stores/settings";
import { useTagBlockRevealStore } from "@/lib/stores/tagBlockReveal";
import { matchingBlockedTag, tagBlockRevealKey } from "@/lib/tagBlocklist";
import { Card, CardContent } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import {
  Check,
  Clock,
  Download,
  Eye,
  Info,
  Play,
  Pencil,
  MoreVertical,
  Star,
  WifiOff,
} from "lucide-react";
import { CoverPlaceholder } from "@/components/CoverPlaceholder";

/** Contact-sheet grid size written by `FfmpegProcessor::extract_storyboard` (R15). */
const STORYBOARD_COLS = 5;
const STORYBOARD_ROWS = 5;
const STORYBOARD_FRAMES = STORYBOARD_COLS * STORYBOARD_ROWS;

function canHoverScrub(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  return window.matchMedia("(hover: hover) and (pointer: fine)").matches;
}

export interface CardWatchState {
  position: number;
  duration: number;
  watched: boolean;
}

type CardItem = MediaItem | Scene;

export type { CardItem };

function formatViewers(n: number): string {
  if (n >= 10_000) return `${Math.round(n / 1000)}k`;
  if (n >= 1_000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

interface SceneCardProps {
  item: CardItem;
  onDownload?: (item: MediaItem) => void;
  onInfo?: (item: MediaItem) => void;
  onWatch?: (item: MediaItem) => void;
  onEdit?: (item: Scene) => void;
  onContextMenu?: (item: CardItem, x: number, y: number) => void;
  selected?: boolean;
  selectionMode?: boolean;
  thumbSrc?: string;
  onClick?: (item: CardItem) => void;
  listView?: boolean;
  /** #26 watch state — progress bar overlay + watched chip (scenes only). */
  watch?: CardWatchState | null;
  /**
   * Q42 offline badge override. When omitted, scenes with an on-device file
   * (mobile local/standalone backend) show the badge automatically — those
   * files play without a LAN connection. Explicit `false` hides it.
   */
  offline?: boolean | null;
  /**
   * Phone grids: Info / Download become small icon buttons on the thumbnail
   * instead of a full-width button row under the title.
   */
  compactActions?: boolean;
}

function isMediaItem(item: CardItem): item is MediaItem {
  return "site_id" in item;
}

function getItemTitle(item: CardItem): string {
  return item.title;
}

function getItemPerformers(item: CardItem): string[] {
  return item.performers;
}

function getItemChannel(item: CardItem): string | undefined {
  return item.channel;
}

function getItemTags(item: CardItem): string[] {
  return item.tags;
}

function getItemDuration(item: CardItem): number | undefined {
  return item.duration;
}

function getItemThumb(i: CardItem, thumbSrc?: string): string | undefined {
  if (thumbSrc) return thumbSrc;
  if (isMediaItem(i)) return i.thumbnail;
  return (i as Scene).thumb;
}

function getItemDescription(item: CardItem): string | undefined {
  if (isMediaItem(item)) return item.description;
  return undefined;
}

function getItemFileSize(item: CardItem): number | undefined {
  if (isMediaItem(item)) return undefined;
  return (item as Scene).file_size;
}

// Q16: resolution badge (WxH) when the backend has probed it.
function getItemResolution(item: CardItem): string | undefined {
  if (isMediaItem(item)) return undefined;
  const scene = item as Scene;
  if (scene.width != null && scene.height != null && scene.width > 0 && scene.height > 0) {
    return `${scene.width}x${scene.height}`;
  }
  return undefined;
}

function getItemSourceSite(item: CardItem): string | undefined {
  if (isMediaItem(item)) return undefined;
  const url = (item as Scene).source_url;
  if (!url) return undefined;
  try {
    const parsed = new URL(url);
    return parsed.hostname.replace(/^www\./, "");
  } catch {
    return undefined;
  }
}

function getItemRating(item: CardItem): number | undefined {
  if (isMediaItem(item)) return undefined;
  const r = (item as Scene).rating;
  if (r != null && r > 0) return r;
  return undefined;
}

/** Thumbnail with optional CSS-sprite hover scrub from `{stem}.storyboard.jpg`. */
function ThumbWithScrub({
  thumb,
  title,
  privateMode,
  storyboardSrc,
  className,
}: {
  thumb?: string;
  title: string;
  privateMode: boolean;
  storyboardSrc?: string;
  className?: string;
}) {
  const [scrubFrame, setScrubFrame] = useState<number | null>(null);
  const [readySrc, setReadySrc] = useState<string | null>(null);
  const [loadGen, setLoadGen] = useState(0);
  /** URL that failed to load; a different `thumb` can try again. */
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const [hoverCapable] = useState(() => canHoverScrub());
  const rootRef = useRef<HTMLDivElement>(null);
  const sheetReady = Boolean(storyboardSrc) && readySrc === storyboardSrc;
  const showImage = Boolean(thumb) && failedSrc !== thumb;

  // Defer fetch until first hover; bump loadGen on each enter so a failed
  // preload (sheet not ready yet) retries when the sidecar appears later.
  useEffect(() => {
    if (loadGen === 0 || !storyboardSrc || !hoverCapable || privateMode) return;
    if (readySrc === storyboardSrc) return;
    const img = new Image();
    let cancelled = false;
    img.onload = () => {
      if (!cancelled) setReadySrc(storyboardSrc);
    };
    img.onerror = () => {
      if (!cancelled) setReadySrc(null);
    };
    img.src = storyboardSrc;
    return () => {
      cancelled = true;
      img.onload = null;
      img.onerror = null;
    };
  }, [loadGen, storyboardSrc, hoverCapable, privateMode, readySrc]);

  const onEnter = useCallback(() => {
    if (!hoverCapable || privateMode || !storyboardSrc) return;
    setLoadGen((g) => g + 1);
  }, [hoverCapable, privateMode, storyboardSrc]);

  const onMove = useCallback(
    (e: React.MouseEvent) => {
      if (!sheetReady || !storyboardSrc || privateMode) return;
      const el = rootRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0) return;
      const x = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
      const frame = Math.min(STORYBOARD_FRAMES - 1, Math.floor(x * STORYBOARD_FRAMES));
      setScrubFrame(frame);
    },
    [sheetReady, storyboardSrc, privateMode],
  );

  const onLeave = useCallback(() => setScrubFrame(null), []);

  const scrubbing = scrubFrame != null && sheetReady && Boolean(storyboardSrc);
  const col = scrubFrame != null ? scrubFrame % STORYBOARD_COLS : 0;
  const row = scrubFrame != null ? Math.floor(scrubFrame / STORYBOARD_COLS) : 0;
  const posX = STORYBOARD_COLS <= 1 ? 0 : (col / (STORYBOARD_COLS - 1)) * 100;
  const posY = STORYBOARD_ROWS <= 1 ? 0 : (row / (STORYBOARD_ROWS - 1)) * 100;

  const thumbClass = cn(
    "h-full w-full object-cover transition-transform duration-300",
    !scrubbing && "group-hover:scale-105",
    privateMode && "scale-110 blur-xl",
    className,
  );

  return (
    <div
      ref={rootRef}
      className="absolute inset-0"
      onMouseEnter={hoverCapable ? onEnter : undefined}
      onMouseMove={hoverCapable ? onMove : undefined}
      onMouseLeave={hoverCapable ? onLeave : undefined}
    >
      {showImage ? (
        <img
          src={thumb}
          alt={privateMode ? "" : title}
          className={cn(thumbClass, scrubbing && "opacity-0")}
          loading="lazy"
          onError={() => {
            if (thumb) setFailedSrc(thumb);
          }}
        />
      ) : (
        <CoverPlaceholder />
      )}
      {scrubbing && storyboardSrc && (
        <div
          aria-hidden
          className="absolute inset-0"
          style={{
            // JSON.stringify quotes + escapes so a poisoned path can't break
            // out of CSS url("...") (XSS via background-image).
            backgroundImage: `url(${JSON.stringify(storyboardSrc.replace(/\\/g, "/"))})`,
            backgroundSize: `${STORYBOARD_COLS * 100}% ${STORYBOARD_ROWS * 100}%`,
            backgroundPosition: `${posX}% ${posY}%`,
            backgroundRepeat: "no-repeat",
          }}
        />
      )}
    </div>
  );
}

function BlockedTagPlaceholder({
  matchedTag,
  revealKey,
  listView,
}: {
  matchedTag: string;
  revealKey: string;
  listView: boolean;
}) {
  const reveal = useTagBlockRevealStore((s) => s.reveal);

  return (
    <Card
      className={cn(
        "overflow-hidden border-dashed border-[var(--color-border)] bg-[var(--color-muted)]/30",
        listView ? "flex flex-row" : "flex h-full flex-col",
      )}
      data-testid="blocked-tag-placeholder"
    >
      <div
        className={cn(
          "flex items-center justify-center bg-[var(--color-secondary)]/60",
          listView ? "h-24 w-40 shrink-0" : "aspect-video w-full",
        )}
        aria-hidden
      >
        <Eye className="h-8 w-8 text-[var(--color-muted-foreground)]" />
      </div>
      <CardContent className="flex flex-1 flex-col justify-center gap-2 p-3">
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Hidden by tag &ldquo;{matchedTag}&rdquo;
        </p>
        {/* span + role=button: Library wraps SceneCard in a <button> for selection */}
        <span
          role="button"
          tabIndex={0}
          className="inline-flex w-fit cursor-pointer items-center rounded-md border border-[var(--color-border)] px-2 py-1 text-xs font-medium hover:bg-[var(--color-secondary)]"
          onClick={(e) => {
            e.stopPropagation();
            e.preventDefault();
            reveal(revealKey);
          }}
          onPointerDown={(e) => e.stopPropagation()}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              e.stopPropagation();
              reveal(revealKey);
            }
          }}
        >
          Show this item
        </span>
      </CardContent>
    </Card>
  );
}

export function SceneCard({
  item,
  onDownload,
  onInfo,
  onWatch,
  onEdit,
  onContextMenu,
  selected = false,
  selectionMode = false,
  thumbSrc,
  onClick,
  listView = false,
  watch,
  offline = null,
  compactActions = false,
}: SceneCardProps) {
  const title = getItemTitle(item);
  const performers = getItemPerformers(item);
  const channel = getItemChannel(item);
  const tags = getItemTags(item);
  const duration = getItemDuration(item);
  const fileSize = getItemFileSize(item);
  const resolution = getItemResolution(item);
  const sourceSite = getItemSourceSite(item);
  const rating = getItemRating(item);
  // #26: fraction watched (0..1) for the overlay bar; hidden when no data.
  const watchFraction =
    watch && !isMediaItem(item) && watch.duration > 0
      ? Math.min(1, Math.max(0, watch.position / watch.duration))
      : null;
  const showWatched = Boolean(watch?.watched) && !isMediaItem(item);
  // Q42: offline badge — explicit override wins; otherwise any scene whose
  // file lives on this device (mobile local/standalone backend, mirroring
  // hasLocalBackend) is playable without a LAN connection.
  const onDeviceBackend = useSettingsStore((s) =>
    getAppRuntime() === "mobile-tauri"
      ? s.settings.engine_mode === "local" || s.settings.engine_mode === "standalone"
      : false,
  );
  const privateMode = useSettingsStore((s) => s.settings.private_mode === true);
  // Prefer a stable empty array — `?? []` in the selector allocates every snapshot
  // and trips React's getSnapshot infinite-loop guard when blocked_tags is unset.
  const blockedTags = useSettingsStore((s) => s.settings.blocked_tags);
  const revealKey = tagBlockRevealKey(
    isMediaItem(item) ? { id: item.id, site_id: item.site_id } : { id: item.id },
  );
  const revealed = useTagBlockRevealStore((s) => Boolean(s.revealed[revealKey]));
  const matchedBlocked = matchingBlockedTag(tags, blockedTags);
  const showBlocked = Boolean(matchedBlocked) && !revealed;

  const showOffline =
    offline ?? (!isMediaItem(item) && Boolean((item as Scene).path) && onDeviceBackend);
  const thumb = getItemThumb(item, thumbSrc);
  const description = getItemDescription(item);
  const storyboardSrc =
    !isMediaItem(item) && !privateMode ? sceneStoryboardUrl(item as Scene) : undefined;

  const [swipeX, setSwipeX] = useState(0);
  const [swiping, setSwiping] = useState(false);
  const pointerStartX = useRef(0);
  const pointerStartY = useRef(0);
  const isTouch = useRef(false);
  const swipeResetTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const hasActions = Boolean(onInfo || onDownload || onWatch || onEdit);
  const showOverlay = !selectionMode;

  const resetSwipe = useCallback(() => {
    setSwipeX(0);
    setSwiping(false);
  }, []);

  const onPointerDown = useCallback(
    (e: React.PointerEvent) => {
      if (selectionMode || !showOverlay) return;
      if (swipeResetTimer.current) clearTimeout(swipeResetTimer.current);
      isTouch.current = e.pointerType === "touch";
      pointerStartX.current = e.clientX;
      pointerStartY.current = e.clientY;
    },
    [selectionMode, showOverlay],
  );

  const onPointerMove = useCallback((e: React.PointerEvent) => {
    if (!isTouch.current) return;
    const dx = e.clientX - pointerStartX.current;
    const dy = e.clientY - pointerStartY.current;
    if (Math.abs(dy) > Math.abs(dx) * 0.6) return;
    setSwiping(true);
    setSwipeX(Math.max(-120, Math.min(120, dx)));
  }, []);

  const onPointerUp = useCallback(
    (e: React.PointerEvent) => {
      if (!swiping || !(e.target as HTMLElement).closest("[data-card-root]")) {
        resetSwipe();
        return;
      }
      if (Math.abs(swipeX) > 60) {
        if (swipeX < -60 && onDownload) {
          void Promise.resolve().then(() => onDownload(item as MediaItem));
        } else if (swipeX > 60 && onWatch) {
          void Promise.resolve().then(() => onWatch(item as MediaItem));
        }
      }
      resetSwipe();
    },
    [swipeX, swiping, onDownload, onWatch, item, resetSwipe],
  );

  if (showBlocked && matchedBlocked) {
    return (
      <BlockedTagPlaceholder
        matchedTag={matchedBlocked}
        revealKey={revealKey}
        listView={listView}
      />
    );
  }

  if (listView) {
    return (
      <Card
        data-card-root
        className="group relative flex overflow-hidden transition-all duration-150 cursor-pointer hover:border-[var(--color-primary)] active:scale-[0.99]"
        onContextMenu={(e) => {
          e.preventDefault();
          if (onContextMenu) onContextMenu(item, e.clientX, e.clientY);
        }}
        onClick={(e) => {
          if (selectionMode || (e.target as HTMLElement).closest("button")) return;
          if (onClick) onClick(item);
        }}
      >
        <div className="w-40 shrink-0 aspect-video bg-[var(--color-muted)] relative overflow-hidden">
          <ThumbWithScrub
            thumb={thumb}
            title={title}
            privateMode={privateMode}
            storyboardSrc={storyboardSrc}
          />
          {duration != null && duration > 0 && (
            <span className="absolute bottom-1 right-1 rounded bg-black/70 px-1.5 py-0.5 text-xs flex items-center gap-1">
              <Clock className="h-3 w-3" />
              {formatDuration(duration)}
            </span>
          )}
          {resolution && (
            <span className="absolute bottom-1 left-1 rounded bg-black/70 px-1.5 py-0.5 text-[10px] tabular-nums">
              {resolution}
            </span>
          )}
          {sourceSite && (
            <span
              className={cn(
                "absolute bottom-1 left-1 rounded bg-black/70 px-1.5 py-0.5 text-[10px]",
                resolution ? "bottom-4" : undefined,
              )}
            >
              {sourceSite}
            </span>
          )}
          {showWatched && (
            <span className="absolute top-1 left-1 flex items-center gap-1 rounded bg-green-600/90 px-1.5 py-0.5 text-[10px] font-medium text-white">
              <Check className="h-3 w-3" />
              Watched
            </span>
          )}
          {showOffline && (
            <span
              className={cn(
                "absolute left-1 flex items-center gap-1 rounded bg-sky-600/90 px-1.5 py-0.5 text-[10px] font-medium text-white",
                showWatched ? "top-6" : "top-1",
              )}
              title="Stored on this device — plays offline"
            >
              <WifiOff className="h-3 w-3" />
              Offline
            </span>
          )}
          {watchFraction != null && watchFraction > 0 && (
            <div className="absolute inset-x-0 bottom-0 h-1 bg-black/60">
              <div
                className="h-full bg-red-500"
                style={{ width: `${Math.round(watchFraction * 100)}%` }}
              />
            </div>
          )}
        </div>

        <CardContent className="flex flex-1 flex-col justify-between p-3 min-w-0">
          <div className="space-y-1 min-w-0">
            <p className="line-clamp-2 text-sm font-medium leading-tight">{title}</p>
            {rating != null && (
              <div className="flex items-center gap-0.5">
                {[1, 2, 3, 4, 5].map((i) => (
                  <Star
                    key={i}
                    className={
                      "h-3 w-3 " +
                      (i <= rating ? "fill-yellow-400 text-yellow-400" : "text-gray-400/50")
                    }
                  />
                ))}
              </div>
            )}
            {(channel || performers.length > 0) && (
              <p className="text-[11px] text-[var(--color-muted-foreground)] truncate">
                {channel || performers.join(", ")}
              </p>
            )}
            {description && (
              <p className="text-[11px] text-[var(--color-muted-foreground)] line-clamp-2">
                {description}
              </p>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-1.5 mt-2">
            {tags.slice(0, 4).map((tag) => (
              <span
                key={tag}
                className="rounded bg-[var(--color-secondary)] px-1.5 py-0.5 text-[10px]"
              >
                {tag}
              </span>
            ))}
            {hasActions && (
              <div className="flex items-center gap-1 ml-auto">
                {onInfo && (
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-7 px-2 text-xs"
                    onClick={(e) => {
                      e.stopPropagation();
                      onInfo(item as MediaItem);
                    }}
                    aria-label="Info"
                  >
                    <Info className="h-3 w-3" />
                  </Button>
                )}
                {onEdit && (
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-7 px-2 text-xs"
                    onClick={(e) => {
                      e.stopPropagation();
                      onEdit(item as Scene);
                    }}
                    aria-label="Edit"
                  >
                    <Pencil className="h-3 w-3" />
                  </Button>
                )}
                {onDownload && (
                  <Button
                    size="sm"
                    variant={onWatch ? "outline" : "default"}
                    className="h-7 px-2 text-xs"
                    onClick={(e) => {
                      e.stopPropagation();
                      onDownload(item as MediaItem);
                    }}
                    aria-label="Download"
                  >
                    <Download className="h-3 w-3" />
                  </Button>
                )}
              </div>
            )}
          </div>
        </CardContent>
      </Card>
    );
  }

  return (
    <Card
      data-card-root
      className={`group relative overflow-hidden transition-all duration-150 cursor-pointer hover:border-[var(--color-primary)] active:scale-[0.98] ${
        selected ? "ring-2 ring-[var(--color-primary)]" : ""
      }`}
      style={
        swipeX !== 0
          ? { transform: `translateX(${swipeX}px)`, transition: "transform 0.1s ease" }
          : undefined
      }
      onContextMenu={(e) => {
        e.preventDefault();
        if (onContextMenu) onContextMenu(item, e.clientX, e.clientY);
      }}
      onClick={(e) => {
        if (selectionMode || (e.target as HTMLElement).closest("button")) return;
        if (onClick) onClick(item);
      }}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={resetSwipe}
      onPointerLeave={resetSwipe}
    >
      <div className="aspect-video bg-[var(--color-muted)] relative overflow-hidden">
        {selectionMode && (
          <label className="absolute top-1 left-1 z-10 flex h-8 w-8 items-center justify-center rounded bg-black/60">
            <input type="checkbox" checked={selected} readOnly className="h-4 w-4" />
          </label>
        )}
        <ThumbWithScrub
          thumb={thumb}
          title={title}
          privateMode={privateMode}
          storyboardSrc={storyboardSrc}
        />

        {showOverlay && (
          <div className="absolute top-1 right-1 z-10 flex gap-1 opacity-0 transition-opacity group-hover:opacity-100 md:opacity-0 [@media(hover:none)]:hidden">
            {onEdit && (
              <Button
                size="sm"
                variant="secondary"
                className="h-8 w-8 p-0 bg-black/65 text-white hover:bg-black/80"
                onClick={(e) => {
                  e.stopPropagation();
                  onEdit(item as Scene);
                }}
                aria-label="Edit"
              >
                <Pencil className="h-3.5 w-3.5" />
              </Button>
            )}
            {onContextMenu && (
              <Button
                size="sm"
                variant="secondary"
                className="h-8 w-8 p-0 bg-black/65 text-white hover:bg-black/80"
                onClick={(e) => {
                  e.stopPropagation();
                  const rect = (e.target as HTMLElement).getBoundingClientRect();
                  onContextMenu(item, rect.left, rect.bottom + 4);
                }}
                aria-label="More actions"
              >
                <MoreVertical className="h-3.5 w-3.5" />
              </Button>
            )}
          </div>
        )}

        {compactActions && !selectionMode && (onInfo || onDownload) && (
          <div className="absolute top-1 right-1 z-10 flex gap-1">
            {onInfo && (
              <button
                type="button"
                className="flex h-7 w-7 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm active:scale-90"
                onClick={(e) => {
                  e.stopPropagation();
                  onInfo(item as MediaItem);
                }}
                aria-label="Info"
              >
                <Info className="h-3.5 w-3.5" />
              </button>
            )}
            {onDownload && (
              <button
                type="button"
                className="flex h-7 w-7 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm active:scale-90"
                onClick={(e) => {
                  e.stopPropagation();
                  onDownload(item as MediaItem);
                }}
                aria-label="Download"
              >
                <Download className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        )}

        {"is_live" in item && item.is_live && (
          <span className="absolute bottom-1.5 left-1.5 flex items-center gap-1.5 rounded bg-black/75 px-1.5 py-0.5 text-[11px] font-medium text-white">
            <span className="rounded-sm bg-red-600 px-1 text-[10px] font-bold leading-4">LIVE</span>
            {item.viewers != null && (
              <span className="flex items-center gap-0.5 tabular-nums">
                <Eye className="h-3 w-3" />
                {formatViewers(item.viewers)}
              </span>
            )}
          </span>
        )}
        {duration != null && duration > 0 && (
          <span className="absolute bottom-1.5 right-1.5 rounded bg-black/75 px-1.5 py-0.5 text-[11px] font-medium tabular-nums text-white flex items-center gap-1">
            <Clock className="h-3 w-3" />
            {formatDuration(duration)}
            {fileSize != null && fileSize > 0 && (
              <span className="text-[var(--color-muted-foreground)]">
                · {formatFileSize(fileSize)}
              </span>
            )}
          </span>
        )}
        {resolution && (
          <span className="absolute bottom-2 left-2 rounded bg-black/70 px-1.5 py-0.5 text-[10px] tabular-nums">
            {resolution}
          </span>
        )}
        {sourceSite && (
          <span
            className={cn(
              "absolute bottom-2 left-2 rounded bg-black/70 px-1.5 py-0.5 text-[10px]",
              resolution ? "bottom-6" : undefined,
            )}
          >
            {sourceSite}
          </span>
        )}
        {showWatched && !selectionMode && (
          <span className="absolute top-2 left-2 flex items-center gap-1 rounded bg-green-600/90 px-1.5 py-0.5 text-[10px] font-medium text-white">
            <Check className="h-3 w-3" />
            Watched
          </span>
        )}
        {showOffline && !selectionMode && (
          <span
            className={cn(
              "absolute left-2 flex items-center gap-1 rounded bg-sky-600/90 px-1.5 py-0.5 text-[10px] font-medium text-white",
              showWatched ? "top-7" : "top-2",
            )}
            title="Stored on this device — plays offline"
          >
            <WifiOff className="h-3 w-3" />
            Offline
          </span>
        )}
        {watchFraction != null && watchFraction > 0 && (
          <div className="absolute inset-x-0 bottom-0 h-1 bg-black/60">
            <div
              className="h-full bg-red-500"
              style={{ width: `${Math.round(watchFraction * 100)}%` }}
            />
          </div>
        )}

        {onWatch && showOverlay && (
          <div className="absolute inset-0 flex items-center justify-center opacity-0 transition-opacity group-hover:opacity-100 bg-black/30 [@media(hover:none)]:hidden">
            <Button
              size="sm"
              className="rounded-full h-12 w-12 p-0 bg-[var(--color-primary)] hover:bg-[var(--color-primary)]/80"
              onClick={(e) => {
                e.stopPropagation();
                onWatch(item as MediaItem);
              }}
              aria-label="Watch"
            >
              <Play className="h-5 w-5" />
            </Button>
          </div>
        )}

        {swipeX !== 0 && (
          <div
            className={`absolute inset-0 flex items-center justify-center transition-opacity duration-150 ${
              Math.abs(swipeX) > 40 ? "opacity-100" : "opacity-50"
            }`}
          >
            <div
              className={`rounded-full p-3 ${
                swipeX < 0 ? "bg-[var(--color-primary)]/90" : "bg-green-500/90"
              }`}
            >
              {swipeX < 0 ? (
                <Download className="h-5 w-5 text-white" />
              ) : (
                <Play className="h-5 w-5 text-white" />
              )}
            </div>
          </div>
        )}
      </div>

      <CardContent className="p-2.5 space-y-1.5">
        <p className="line-clamp-2 text-xs font-medium leading-tight">{title}</p>
        {rating != null && (
          <div className="flex items-center gap-0.5">
            {[1, 2, 3, 4, 5].map((i) => (
              <Star
                key={i}
                className={
                  "h-3 w-3 " +
                  (i <= rating ? "fill-yellow-400 text-yellow-400" : "text-gray-400/50")
                }
              />
            ))}
          </div>
        )}

        {(channel || performers.length > 0) &&
          (channel || performers.join(", ")).trim().toLowerCase() !==
            title.trim().toLowerCase() && (
            <p className="text-[10px] text-[var(--color-muted-foreground)] truncate">
              {channel || performers.join(", ")}
            </p>
          )}

        {tags.length > 0 && (
          <div className="flex flex-wrap gap-1">
            {tags.slice(0, 3).map((tag) => (
              <span
                key={tag}
                className="rounded bg-[var(--color-secondary)] px-1.5 py-0.5 text-[10px]"
              >
                {tag}
              </span>
            ))}
          </div>
        )}

        {hasActions && !compactActions && (
          <div className="flex gap-1.5 pt-1">
            {onInfo && (
              <Button
                size="sm"
                variant="outline"
                className="flex-1 px-1.5 sm:px-3 h-8 text-xs"
                onClick={(e) => {
                  e.stopPropagation();
                  onInfo(item as MediaItem);
                }}
                aria-label="Info"
              >
                <Info className="h-3.5 w-3.5" />
                <span className="hidden sm:inline ml-1">Info</span>
              </Button>
            )}
            {onDownload && (
              <Button
                size="sm"
                variant={onWatch ? "outline" : "default"}
                className="flex-1 px-1.5 sm:px-3 h-8 text-xs"
                onClick={(e) => {
                  e.stopPropagation();
                  onDownload(item as MediaItem);
                }}
                aria-label="Download"
              >
                <Download className="h-3.5 w-3.5" />
                <span className="hidden sm:inline ml-1">Download</span>
              </Button>
            )}
          </div>
        )}
      </CardContent>
    </Card>
  );
}

function formatDuration(seconds: number): string {
  const m = Math.floor(seconds / 60);
  const s = Math.round(seconds % 60);
  if (m >= 60) {
    const h = Math.floor(m / 60);
    const rm = m % 60;
    return `${h}:${rm.toString().padStart(2, "0")}:${s.toString().padStart(2, "0")}`;
  }
  return `${m}:${s.toString().padStart(2, "0")}`;
}

function formatFileSize(bytes: number): string {
  if (bytes >= 1073741824) {
    return `${(bytes / 1073741824).toFixed(1)} GB`;
  }
  if (bytes >= 1048576) {
    return `${(bytes / 1048576).toFixed(0)} MB`;
  }
  return `${(bytes / 1024).toFixed(0)} KB`;
}

export { formatDuration, formatFileSize };
