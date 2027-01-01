import { useCallback, useEffect, useRef, useState } from "react";
import { Link } from "@tanstack/react-router";
import { toast } from "react-hot-toast";
import {
  AlertCircle,
  AppWindow,
  ChevronDown,
  ChevronUp,
  CircleDot,
  Download,
  ExternalLink,
  Heart,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  ScanFace,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import { api } from "@/lib/api/client";
import { openExternal } from "@/lib/external";
import { isOfflineQueuedError } from "@/lib/offlineOutbox";
import { HlsVideoPlayer, STREAM_URL_EXPIRED_ERROR } from "@/components/HlsVideoPlayer";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import {
  swipeItemKey,
  type ResolvedStream,
  type UseSwipeFeedResult,
} from "@/lib/hooks/useSwipeFeed";
import type { MediaItem } from "@/lib/types";

/**
 * Full-screen Reels-style swipe feed for Explore.
 *
 * Gesture model follows the reference HTML prototype: a right-edge swipe
 * zone (65px, `touch-action: none`) so touches inside embed iframes still
 * navigate, 80px commit threshold, `transition: none` while dragging then
 * `0.35s cubic-bezier(0.22, 1, 0.36, 1)` on release, max ~3 cards mounted
 * (current ± the hook's window), and a hint pill until the first swipe.
 * Pointer Events unify touch + mouse; the same handlers also work on the
 * card itself for HLS cards.
 */

export const SWIPE_COMMIT_THRESHOLD_PX = 80;
export const SWIPE_EDGE_RESISTANCE = 0.35;
export const SWIPE_TRANSITION = "transform 0.35s cubic-bezier(0.22, 1, 0.36, 1)";

const RECORD_DEFAULT_SECS = 15 * 60;
/** Re-resolve a current HLS card that has not started (or frozen) this long. */
export const SWIPE_STALL_RETRY_MS = 1500;
const SWIPE_STALL_ERROR_MS = 6000;
const SWIPE_FREEZE_POLL_MS = 400;

function performerSlug(item: MediaItem): string {
  return item.channel ?? item.performers[0] ?? item.title;
}

function roomSubject(item: MediaItem): string {
  const slug = performerSlug(item);
  const desc = item.description?.trim() ?? "";
  if (desc && desc !== slug && desc !== item.title) return desc;
  if (desc) return desc;
  const title = item.title?.trim() ?? "";
  if (title && title !== slug && title !== item.channel) return title;
  return "";
}

function embedSrcWithNonce(url: string, nonce: number): string {
  try {
    const parsed = new URL(url);
    parsed.searchParams.set("_r", String(nonce));
    return parsed.toString();
  } catch {
    const join = url.includes("?") ? "&" : "?";
    return `${url}${join}_r=${nonce}`;
  }
}

function formatViewers(n: number): string {
  if (n >= 10_000) return `${Math.round(n / 1000)}k`;
  if (n >= 1_000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

function openInViewer(url: string): void {
  api.openInAppViewer(url).catch((viewerError) => {
    console.error("in-app viewer failed, opening browser instead:", viewerError);
    void openExternal(url).catch(console.error);
  });
}

interface SwipeCardProps {
  item: MediaItem;
  resolved?: ResolvedStream;
  isCurrent: boolean;
  /** null = user hasn't toggled yet; let HlsVideoPlayer's autoplay policy decide. */
  muted: boolean | null;
  onRetryResolve: (item: MediaItem) => void;
  /** Mirror the player's real element mute state (autoplay fallback, pill). */
  onPlayerMutedChange?: (muted: boolean) => void;
  /** Report play/pause so the root-level rail can mirror it. */
  onPlayingChange?: (playing: boolean) => void;
  /** Register the card's play-toggle so the root rail can drive it. */
  onRegisterTogglePlay?: (toggle: (() => void) | null) => void;
  /** Bumped when the app returns to foreground so embed iframes remount. */
  resumeNonce: number;
}

function SwipeCard({
  item,
  resolved,
  isCurrent,
  muted,
  onRetryResolve,
  onPlayerMutedChange,
  onPlayingChange,
  onRegisterTogglePlay,
  resumeNonce,
}: SwipeCardProps) {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [videoError, setVideoError] = useState("");
  /**
   * True after an explicit user pause. System pauses while the document is
   * hidden must not set this — otherwise a brief app switch would look like
   * a user pause and the live card would stay frozen on return.
   */
  const userPausedRef = useRef(false);

  // Only force the element mute once the user has explicitly toggled, so the
  // player's own unmuted-autoplay attempt (and its "Tap to unmute" pill when
  // the browser blocks it) isn't overridden on mount. The `null` sentinel =
  // "user hasn't chosen yet". HlsVideoPlayer syncs the companion split-audio
  // element on volumechange, so flipping the video is enough.
  const userMuted = muted;
  useEffect(() => {
    if (userMuted === null) return;
    const video = videoRef.current;
    if (video) video.muted = userMuted;
  }, [userMuted, resolved?.streamUrl]);

  const togglePlay = useCallback(() => {
    const video = videoRef.current;
    if (!video) return;
    if (video.paused) {
      userPausedRef.current = false;
      void video.play().catch(() => setPlaying(false));
    } else {
      userPausedRef.current = true;
      video.pause();
    }
  }, []);

  const [metaExpanded, setMetaExpanded] = useState(false);

  // Frozen-poster watchdog: a current HLS card that never reaches `playing`
  // (manifest/segments failing — e.g. proxy 401/403) re-resolves once for a
  // fresh URL, then surfaces the tap-to-retry overlay instead of silently
  // sitting paused. Reset whenever playback actually starts.
  const stallRetryRef = useRef(false);

  // Fatal player error: the usual cause is an expired CDN session — the edge
  // URL carries a short-lived `?session=` id, so a stream that played fine
  // for minutes starts failing every playlist/segment request. Re-resolve
  // once for a fresh URL (the hook evicts the cached resolution) before
  // showing the tap-to-retry overlay.
  const fatalRetryRef = useRef(false);
  // Reset user-pause when the card is no longer current or the stream URL
  // changes (swipe-back / re-resolve remounts autoPlay).
  useEffect(() => {
    userPausedRef.current = false;
  }, [isCurrent, resolved?.streamUrl]);

  // Swipe-back remounts the player with a cached URL. Try play immediately
  // instead of waiting for the stall watchdog. Skip when the user paused.
  useEffect(() => {
    if (!isCurrent || resolved?.kind !== "hls") return;
    if (userPausedRef.current) return;
    const video = videoRef.current;
    if (video?.paused) {
      void video.play().catch(() => setPlaying(false));
    }
  }, [isCurrent, resolved?.kind, resolved?.streamUrl, resumeNonce]);

  useEffect(() => {
    if (!isCurrent || resolved?.kind !== "hls" || !resolved.streamUrl) return;
    if (userPausedRef.current) return;
    if (playing) {
      stallRetryRef.current = false;
      return;
    }
    const retryTimer = window.setTimeout(() => {
      if (stallRetryRef.current) return;
      stallRetryRef.current = true;
      onRetryResolve(item);
    }, SWIPE_STALL_RETRY_MS);
    const errorTimer = window.setTimeout(() => {
      setVideoError("Playback stalled — the stream isn't loading. Tap to retry.");
    }, SWIPE_STALL_ERROR_MS);
    return () => {
      window.clearTimeout(retryTimer);
      window.clearTimeout(errorTimer);
    };
  }, [isCurrent, resolved?.kind, resolved?.streamUrl, playing, item, onRetryResolve]);

  // Frozen live frame: `playing` can stay true after a 1s app switch while
  // currentTime stops advancing. Recover, then re-resolve a stale URL.
  useEffect(() => {
    if (!isCurrent || resolved?.kind !== "hls") return;
    let lastTime = videoRef.current?.currentTime ?? 0;
    let stuckMs = 0;
    const id = window.setInterval(() => {
      if (document.visibilityState === "hidden") return;
      const video = videoRef.current;
      if (!video || video.paused) {
        stuckMs = 0;
        lastTime = video?.currentTime ?? lastTime;
        return;
      }
      if (Math.abs(video.currentTime - lastTime) > 0.05) {
        lastTime = video.currentTime;
        stuckMs = 0;
        return;
      }
      stuckMs += SWIPE_FREEZE_POLL_MS;
      if (stuckMs < SWIPE_STALL_RETRY_MS) return;
      stuckMs = 0;
      void video.play().catch(() => {});
      if (!stallRetryRef.current) {
        stallRetryRef.current = true;
        onRetryResolve(item);
      }
    }, SWIPE_FREEZE_POLL_MS);
    return () => window.clearInterval(id);
  }, [isCurrent, resolved?.kind, resolved?.streamUrl, item, onRetryResolve]);

  // Surface play state + toggle to the root-level rail (the card itself no
  // longer renders action buttons — inside the transformed track they lost
  // hit-testing to the swipe zone/media on Android WebView).
  useEffect(() => {
    onPlayingChange?.(playing);
  }, [playing, onPlayingChange]);
  useEffect(() => {
    if (!isCurrent) return;
    onRegisterTogglePlay?.(togglePlay);
    return () => onRegisterTogglePlay?.(null);
  }, [isCurrent, togglePlay, onRegisterTogglePlay]);

  const slug = performerSlug(item);
  const liveSite =
    item.site_id === "chaturbate" || item.site_id === "stripchat" ? item.site_id : null;

  return (
    <div className="relative h-full w-full overflow-hidden bg-black">
      {/* Blurred poster backdrop fills letterbox bars on portrait phones */}
      {item.thumbnail && (
        <img
          src={item.thumbnail}
          alt=""
          aria-hidden="true"
          className="absolute inset-0 h-full w-full scale-110 object-cover opacity-50 blur-xl"
          draggable={false}
        />
      )}
      {/* Media surface — contain (never crop) on mobile, centred in the slide.
          The embed keeps its native 16:9 box instead of stretching full-height. */}
      {isCurrent && resolved?.kind === "hls" && resolved.streamUrl ? (
        <div
          role="button"
          aria-label={playing ? "Pause video" : "Play video"}
          tabIndex={0}
          className="absolute inset-0 flex h-full w-full cursor-pointer items-center justify-center"
          onClick={togglePlay}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              togglePlay();
            }
          }}
        >
          <HlsVideoPlayer
            ref={videoRef}
            src={resolved.streamUrl}
            audioSrc={resolved.audioUrl}
            controls={false}
            autoPlay
            playsInline
            preload="auto"
            poster={item.thumbnail}
            showPip={false}
            fullscreenButton={false}
            isLive
            className="h-full w-full object-contain"
            onPlay={() => {
              userPausedRef.current = false;
              fatalRetryRef.current = false;
              setPlaying(true);
            }}
            onPause={() => {
              setPlaying(false);
              // Hidden-document pause is the WebView backgrounding the video,
              // not the user. Keep userPausedRef false so resume can restart.
              if (document.visibilityState !== "hidden") {
                userPausedRef.current = true;
              }
            }}
            onMutedChange={(m) => onPlayerMutedChange?.(m)}
            onError={(mediaError) => {
              setPlaying(false);
              if (!fatalRetryRef.current) {
                fatalRetryRef.current = true;
                onRetryResolve(item);
                return;
              }
              setVideoError(mediaError?.code === 4 ? STREAM_URL_EXPIRED_ERROR : "Playback failed.");
            }}
            wrapperClassName="flex items-center justify-center"
          />
        </div>
      ) : isCurrent && resolved?.kind === "embed" && resolved.embedUrl ? (
        <div className="absolute inset-0 flex items-center justify-center">
          <iframe
            key={`${resolved.embedUrl}:${resumeNonce}`}
            src={embedSrcWithNonce(resolved.embedUrl, resumeNonce)}
            className="aspect-video max-h-full w-full border-0"
            style={{ touchAction: "manipulation" }}
            title={`${item.title} live stream`}
            allow="autoplay; encrypted-media; fullscreen; picture-in-picture"
            allowFullScreen
          />
        </div>
      ) : (
        <>
          {item.thumbnail ? (
            <img
              src={item.thumbnail}
              alt=""
              className="absolute inset-0 h-full w-full object-contain"
              draggable={false}
            />
          ) : (
            <div className="absolute inset-0 flex items-center justify-center bg-[var(--color-muted)] text-[var(--color-muted-foreground)]">
              <ScanFace className="h-16 w-16 opacity-40" />
            </div>
          )}
        </>
      )}
      <div className="pointer-events-none absolute inset-0 bg-gradient-to-t from-black/70 via-transparent to-black/40" />

      {/* Resolving / error / state captions */}
      {isCurrent && !resolved && (
        <div className="absolute inset-x-0 top-1/2 flex -translate-y-1/2 flex-col items-center gap-2 text-white/80">
          <Loader2 className="h-8 w-8 animate-spin" />
          <p className="text-sm">Resolving stream…</p>
        </div>
      )}

      {isCurrent && resolved?.kind === "offline" && (
        <div className="absolute inset-x-0 top-1/2 mx-auto flex w-[85%] max-w-sm -translate-y-1/2 flex-col items-center gap-2 rounded-xl bg-black/75 px-4 py-4 text-center text-white">
          <AlertCircle className="h-6 w-6 text-amber-300" />
          <p className="text-sm">This room looks offline or in a private show — nothing to play.</p>
        </div>
      )}

      {isCurrent && (resolved?.kind === "unplayable" || resolved?.kind === "error") && (
        <div className="absolute inset-x-0 top-1/2 mx-auto flex w-[85%] max-w-sm -translate-y-1/2 flex-col items-center gap-3 rounded-xl bg-black/75 px-4 py-4 text-center text-white">
          <p className="text-sm font-medium">Stream unavailable in-app</p>
          <p className="text-xs text-white/70">
            {resolved.kind === "error" && resolved.streamError
              ? resolved.streamError
              : "This source can't be played inside the app yet — open the room instead."}
          </p>
          <div className="flex flex-wrap justify-center gap-2">
            <Button size="sm" className="min-h-11" onClick={() => openInViewer(item.url)}>
              <AppWindow className="mr-1.5 h-4 w-4" />
              Open in viewer
            </Button>
            <Button
              size="sm"
              variant="outline"
              className="min-h-11 border-white/30 text-white hover:bg-white/10"
              onClick={() => void openExternal(item.url).catch(console.error)}
            >
              <ExternalLink className="mr-1.5 h-4 w-4" />
              Browser
            </Button>
            {resolved.kind === "error" && (
              <Button
                size="sm"
                variant="outline"
                className="min-h-11 border-white/30 text-white hover:bg-white/10"
                onClick={() => onRetryResolve(item)}
              >
                <RefreshCw className="mr-1.5 h-4 w-4" />
                Retry
              </Button>
            )}
          </div>
        </div>
      )}

      {isCurrent && videoError && resolved?.kind === "hls" && (
        <button
          type="button"
          onClick={() => {
            setVideoError("");
            onRetryResolve(item);
          }}
          className="absolute inset-x-0 top-1/2 mx-auto flex w-[85%] max-w-sm -translate-y-1/2 flex-col items-center gap-2 rounded-xl bg-black/80 px-4 py-4 text-center text-white"
        >
          <span className="text-sm">{videoError}</span>
          <span className="text-xs font-medium underline underline-offset-2">Tap to retry</span>
        </button>
      )}

      {/* LIVE badge — below the top bar (close button), accounts for safe-area */}
      {item.is_live && (
        <span
          className="absolute left-3 flex items-center gap-1 rounded bg-red-600 px-1.5 py-0.5 text-[11px] font-bold text-white"
          style={{ top: "calc(max(0.75rem, env(safe-area-inset-top)) + 3rem)" }}
        >
          <CircleDot className="h-3 w-3" />
          LIVE
          {item.viewers != null && item.viewers > 0 ? ` · ${formatViewers(item.viewers)}` : ""}
        </span>
      )}

      {/* Action rail lives at the SwipeFeed root (z-30) — inside this
          transformed track it lost hit-testing on Android WebView. */}

      {/* Bottom-left metadata. Wrapper is pointer-events-none so taps on
          padding still reach the card play/pause surface; only the performer
          link and expand controls receive hits. */}
      <div
        data-testid="swipe-card-meta"
        className="pointer-events-none absolute bottom-0 left-0 right-20 p-4 pb-[max(1.25rem,env(safe-area-inset-bottom))] text-white"
      >
        {liveSite && slug ? (
          <Link
            to="/live/$site/$slug"
            search={{
              fromSearch: "0",
              searchQuery: "",
              roomUrl: item.url,
              streamUrl: item.stream_url ?? "",
              country: "",
              category: "",
            }}
            params={{ site: liveSite, slug }}
            className="pointer-events-auto text-base font-bold underline-offset-2 hover:underline"
          >
            @{slug}
          </Link>
        ) : (
          <p className="text-base font-bold">{item.performers[0] ?? item.title}</p>
        )}
        {(() => {
          const subject = roomSubject(item);
          const tags = item.tags.filter((t) => t.trim());
          const shownTags = metaExpanded ? tags : tags.slice(0, 6);
          if (!subject && tags.length === 0) return null;
          return (
            <>
              {subject ? (
                <button
                  type="button"
                  className="pointer-events-auto mt-0.5 block w-full text-left text-sm text-white/90"
                  aria-expanded={metaExpanded}
                  aria-label={metaExpanded ? "Collapse room details" : "Show room details"}
                  onClick={(e) => {
                    e.stopPropagation();
                    setMetaExpanded((v) => !v);
                  }}
                >
                  <span className={metaExpanded ? "whitespace-pre-wrap" : "line-clamp-2"}>
                    {subject}
                  </span>
                </button>
              ) : null}
              {tags.length > 0 && (
                <div className="mt-1.5 flex flex-wrap gap-1">
                  {shownTags.map((tag) => (
                    <span
                      key={tag}
                      className="rounded-full bg-white/15 px-2 py-0.5 text-[11px] text-white/90"
                    >
                      {tag}
                    </span>
                  ))}
                  {tags.length > 6 && (
                    <button
                      type="button"
                      className="pointer-events-auto rounded-full bg-white/10 px-2 py-0.5 text-[11px] text-white/80"
                      onClick={(e) => {
                        e.stopPropagation();
                        setMetaExpanded((v) => !v);
                      }}
                    >
                      {metaExpanded ? "less" : `+${tags.length - 6}`}
                    </button>
                  )}
                </div>
              )}
            </>
          );
        })()}
        {resolved?.kind === "embed" && (
          <p className="mt-1 text-[11px] text-white/60">
            Site embed player — swipe the right edge to move on.
          </p>
        )}
      </div>
    </div>
  );
}

function RailButton({
  label,
  onClick,
  children,
  className,
  ...rest
}: {
  label: string;
  onClick: () => void;
  children: React.ReactNode;
} & React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className={cn(
        "flex h-11 w-11 shrink-0 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm transition hover:bg-black/75 active:scale-95 disabled:opacity-30 [@media(max-height:500px)]:h-9 [@media(max-height:500px)]:w-9",
        className,
      )}
      {...rest}
    >
      {children}
    </button>
  );
}

export interface SwipeFeedProps {
  feed: UseSwipeFeedResult;
  likedIds: readonly string[];
  onToggleLike: (item: MediaItem) => void;
  onClose: () => void;
  onInfo?: (item: MediaItem) => void;
}

export function SwipeFeed({ feed, likedIds, onToggleLike, onClose, onInfo }: SwipeFeedProps) {
  // Feed-level mute persists across swipes (session state, not persisted).
  // null = user hasn't toggled yet: HlsVideoPlayer tries unmuted autoplay and
  // shows its own "Tap to unmute" pill if the browser blocks it, instead of
  // us forcing muted=true on every card. Embed cards can't be muted from the
  // parent (cross-origin iframe) — their controls live inside the embed.
  const [muted, setMuted] = useState<boolean | null>(null);
  const onToggleMute = useCallback(() => {
    setMuted((m) => (m === null ? true : !m));
  }, []);
  // Mirror real element state reported by the current player (autoplay
  // fallback muted it, or the user tapped its unmute pill): the buttons
  // must never claim "Mute" while the element is already silent.
  const onPlayerMutedChange = useCallback((m: boolean) => {
    setMuted((prev) => (prev === m ? prev : m));
  }, []);
  const {
    items,
    currentIndex,
    windowItems,
    loading,
    loadingMore,
    error,
    hasMore,
    failedSourceIds,
    resolved,
    resolveItem,
    evictResolved,
    goNext,
    goPrev,
    reload,
  } = feed;

  const [dragOffset, setDragOffset] = useState<number | null>(null);
  const [hasSwiped, setHasSwiped] = useState(false);
  const [slideHeight, setSlideHeight] = useState(0);
  const dragRef = useRef<{
    startY: number;
    lastY: number;
    pointerId: number;
    moved: boolean;
  } | null>(null);
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const wheelLockRef = useRef(0);
  /** Timestamp of the last real drag; the click it still fires must not toggle play. */
  const lastDragEndRef = useRef(0);
  /** Bumped when the app returns to foreground so embed/HLS cards remount/resume. */
  const [resumeNonce, setResumeNonce] = useState(0);

  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === "visible") {
        setResumeNonce((n) => n + 1);
      }
    };
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("pageshow", onVisible);
    return () => {
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("pageshow", onVisible);
    };
  }, []);

  // Lock page scroll while the full-screen feed is mounted.
  useEffect(() => {
    const prev = document.documentElement.style.overflow;
    document.documentElement.style.overflow = "hidden";
    return () => {
      document.documentElement.style.overflow = prev;
    };
  }, []);

  // Track viewport height in state (refs may not be read during render) so
  // the drag transform can be expressed in px like the prototype.
  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const update = () => setSlideHeight(el.clientHeight);
    update();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", update);
      return () => window.removeEventListener("resize", update);
    }
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const retryResolve = useCallback(
    (item: MediaItem) => {
      // Evict the cached failure then re-resolve.
      evictResolved(item);
      void resolveItem(item);
    },
    [evictResolved, resolveItem],
  );

  // --- Root-level rail state -------------------------------------------------
  // The rail renders here (z-30, sibling of the top bar) instead of inside
  // the current card: inside the transformed track, Android WebView gave
  // the swipe zone / media surface the hit-test and every rail tap died.
  const [railPlaying, setRailPlaying] = useState(false);
  const togglePlayRef = useRef<(() => void) | null>(null);
  const onRegisterTogglePlay = useCallback((toggle: (() => void) | null) => {
    togglePlayRef.current = toggle;
  }, []);
  const onCardPlayingChange = useCallback((p: boolean) => setRailPlaying(p), []);
  // Reset the mirror whenever the current card changes; the new card
  // reports its real state on mount/play. The outgoing card's cleanup
  // deregisters its toggle, so we only reset the playing state here.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- index-change reset pattern
    setRailPlaying(false);
  }, [currentIndex]);

  const currentItem =
    currentIndex >= 0 && currentIndex < items.length ? items[currentIndex] : undefined;
  const currentResolvedKind = currentItem
    ? resolved.get(swipeItemKey(currentItem))?.kind
    : undefined;
  const currentLiked = currentItem ? likedIds.includes(swipeItemKey(currentItem)) : false;

  const handleRailDownload = useCallback(async () => {
    if (!currentItem) return;
    try {
      if (currentItem.is_live) {
        await api.recordLivestream(currentItem.url, RECORD_DEFAULT_SECS);
        toast.success("Recording queued (15 min) — see Downloads");
      } else {
        await api.queueDownload(currentItem.url, currentItem.site_id, currentItem.title);
        toast.success("Download queued");
      }
    } catch (e) {
      if (isOfflineQueuedError(e)) {
        toast.success(e.message);
        return;
      }
      const msg = e instanceof Error ? e.message : "Failed to queue";
      toast.error(msg.replace(/^site error:\s*/i, ""));
    }
  }, [currentItem]);

  const commit = useCallback(
    (deltaY: number) => {
      if (deltaY < -SWIPE_COMMIT_THRESHOLD_PX) {
        goNext();
        setHasSwiped(true);
      } else if (deltaY > SWIPE_COMMIT_THRESHOLD_PX) {
        goPrev();
        setHasSwiped(true);
      }
    },
    [goNext, goPrev],
  );

  const onPointerDown = useCallback((e: React.PointerEvent) => {
    if (dragRef.current) return;
    // Never start a drag from an action button/link/input (rail, top bar).
    if ((e.target as HTMLElement).closest("button, a, input, select, textarea")) return;
    dragRef.current = {
      startY: e.clientY,
      lastY: e.clientY,
      pointerId: e.pointerId,
      moved: false,
    };
    setDragOffset(0);
  }, []);

  const onPointerMove = useCallback(
    (e: React.PointerEvent) => {
      const drag = dragRef.current;
      if (!drag || e.pointerId !== drag.pointerId) return;
      const raw = e.clientY - drag.startY;
      drag.moved = Math.abs(raw) > 10;
      drag.lastY = e.clientY;
      // Damp overshoot past the first/last item (prototype has none).
      const atStart = currentIndex <= 0 && raw > 0;
      const atEnd = currentIndex >= items.length - 1 && raw < 0;
      const damped = atStart || atEnd ? raw * SWIPE_EDGE_RESISTANCE : raw;
      setDragOffset(damped);
    },
    [currentIndex, items.length],
  );

  const onPointerUp = useCallback(
    (e: React.PointerEvent) => {
      const drag = dragRef.current;
      if (!drag || e.pointerId !== drag.pointerId) return;
      const deltaY = drag.lastY - drag.startY;
      dragRef.current = null;
      setDragOffset(null);
      if (Math.abs(deltaY) > 10) {
        // The browser still fires a click after pointerup on the video
        // surface — swallow it so a swipe doesn't toggle play/pause.
        lastDragEndRef.current = Date.now();
        commit(deltaY);
      }
    },
    [commit],
  );

  const onPointerCancel = useCallback(() => {
    dragRef.current = null;
    setDragOffset(null);
  }, []);

  // Capture-phase click guard: a click landing <400ms after a real drag
  // is the synthetic tail of that drag, not a user tap.
  const onClickCapture = useCallback((e: React.MouseEvent) => {
    if (Date.now() - lastDragEndRef.current < 400) {
      e.preventDefault();
      e.stopPropagation();
    }
  }, []);

  // Keyboard ↑/↓ parity (desktop).
  useEffect(() => {
    function handleKey(e: KeyboardEvent) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        goNext();
        setHasSwiped(true);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        goPrev();
        setHasSwiped(true);
      } else if (e.key === "Escape") {
        onClose();
      }
    }
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [goNext, goPrev, onClose]);

  const onWheel = useCallback(
    (e: React.WheelEvent) => {
      const now = Date.now();
      if (now - wheelLockRef.current < 450) return;
      if (Math.abs(e.deltaY) < 24) return;
      wheelLockRef.current = now;
      if (e.deltaY > 0) goNext();
      else goPrev();
      setHasSwiped(true);
    },
    [goNext, goPrev],
  );

  const baseOffset = slideHeight > 0 ? -currentIndex * slideHeight : 0;
  const trackTransform =
    dragOffset !== null
      ? `translateY(${baseOffset + dragOffset}px)`
      : `translateY(${-currentIndex * 100}dvh)`;
  const trackTransition = dragOffset !== null ? "none" : SWIPE_TRANSITION;
  const currentResolved =
    currentIndex >= 0 && currentIndex < items.length
      ? resolved.get(swipeItemKey(items[currentIndex]))
      : undefined;

  return (
    <div
      ref={wrapRef}
      data-testid="swipe-feed"
      className="fixed inset-0 z-50 h-[100dvh] w-full overflow-hidden bg-black"
      style={{ touchAction: "none" }}
      onWheel={onWheel}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerCancel}
      onClickCapture={onClickCapture}
    >
      {/* Top bar */}
      <div className="absolute inset-x-0 top-0 z-30 flex items-center justify-between px-3 pt-[max(0.75rem,env(safe-area-inset-top))]">
        <Button
          variant="ghost"
          size="icon"
          aria-label="Back to grid"
          onClick={onClose}
          className="h-11 w-11 rounded-full bg-black/55 text-white hover:bg-black/75"
        >
          <X className="h-5 w-5" />
        </Button>
        <div className="flex items-center gap-2">
          {loadingMore && <Loader2 className="h-4 w-4 animate-spin text-white/70" />}
          <span className="rounded-full bg-black/55 px-2.5 py-1 text-xs text-white/85">
            {items.length > 0 ? `${currentIndex + 1} / ${items.length}` : ""}
          </span>
          {currentResolved?.kind === "hls" && (
            <Button
              variant="ghost"
              size="icon"
              aria-label={muted === false ? "Mute" : "Unmute"}
              aria-pressed={muted === false}
              onClick={onToggleMute}
              className="h-11 w-11 rounded-full bg-black/55 text-white hover:bg-black/75"
            >
              {muted === false ? <Volume2 className="h-5 w-5" /> : <VolumeX className="h-5 w-5" />}
            </Button>
          )}
        </div>
      </div>

      {loading && items.length === 0 ? (
        <div className="flex h-full flex-col items-center justify-center gap-3 text-white/70">
          <Loader2 className="h-10 w-10 animate-spin" />
          <p className="text-sm">Loading live feed…</p>
        </div>
      ) : error && items.length === 0 ? (
        <div className="flex h-full items-center justify-center p-4">
          <div className="flex max-w-sm flex-col items-center gap-3 rounded-xl border border-red-400/30 bg-red-400/10 px-6 py-8 text-center">
            <AlertCircle className="h-8 w-8 text-red-400" />
            <p className="text-sm text-red-200">{error}</p>
            <Button size="sm" variant="outline" onClick={() => void reload()}>
              Retry
            </Button>
          </div>
        </div>
      ) : items.length === 0 ? (
        <div className="flex h-full items-center justify-center p-4">
          <div className="flex max-w-sm flex-col items-center gap-2 text-center text-white/80">
            <p className="text-base font-medium">Nothing in the feed</p>
            <p className="text-sm text-white/60">
              No live rooms matched your sources and exclusions. Try removing an exclusion or adding
              a source.
            </p>
            <Button size="sm" variant="outline" className="mt-2" onClick={onClose}>
              Back to grid
            </Button>
          </div>
        </div>
      ) : (
        <>
          {/* Right-edge swipe zone — rendered BEFORE the track on purpose.
              The track is transformed (its own stacking context), so it
              always paints above this sibling zone; that keeps the card
              rail (inside the track) clickable where it overlaps the zone,
              while touches over embed iframes still land on the zone.
              Gesture handlers live on the root and receive bubbled events. */}
          <div
            aria-hidden="true"
            data-testid="swipe-zone"
            className="absolute right-0 top-0 z-10 h-full w-[65px]"
            style={{ touchAction: "none" }}
          />

          {/* Vertical track — only window items mounted (≤3 cards).
              Each slide is absolutely positioned at its index offset; the
              track itself translates by -currentIndex (prototype model). */}
          <div
            className="absolute inset-0 will-change-transform"
            style={{ transform: trackTransform, transition: trackTransition }}
          >
            {windowItems.map(({ item, index }) => (
              <div
                key={swipeItemKey(item)}
                data-swipe-index={index}
                className="absolute left-0 top-0 h-[100dvh] w-full"
                style={{ transform: `translateY(${index * 100}dvh)` }}
              >
                <SwipeCard
                  item={item}
                  resolved={resolved.get(swipeItemKey(item))}
                  isCurrent={index === currentIndex}
                  muted={muted}
                  onRetryResolve={retryResolve}
                  onPlayerMutedChange={onPlayerMutedChange}
                  onPlayingChange={index === currentIndex ? onCardPlayingChange : undefined}
                  onRegisterTogglePlay={index === currentIndex ? onRegisterTogglePlay : undefined}
                  resumeNonce={resumeNonce}
                />
              </div>
            ))}
            {!hasMore && currentIndex >= items.length - 1 && (
              <div
                className="absolute left-0 top-0 flex h-[100dvh] w-full flex-col items-center justify-center gap-3 p-6 text-center text-white"
                style={{ transform: `translateY(${items.length * 100}dvh)` }}
              >
                <p className="text-lg font-semibold">You're caught up</p>
                <p className="max-w-xs text-sm text-white/60">
                  That's the end of the loaded feed for your current sources and exclusions.
                </p>
                <Button
                  variant="outline"
                  className="mt-2 min-h-11 border-white/30 text-white hover:bg-white/10"
                  onClick={() => void reload()}
                >
                  <RefreshCw className="mr-1.5 h-4 w-4" />
                  Reload feed
                </Button>
              </div>
            )}
          </div>

          {/* Root-level action rail (z-30, same layer as the top bar).
              Rendered AFTER the track and swipe zone so it wins hit-testing
              everywhere — including where it overlaps the 65px zone.
              Pointer handlers on the root exclude drags from buttons via
              closest("button,..."). Compact density on short viewports. */}
          {currentItem && (
            <div
              className="absolute right-2 z-30 flex max-h-[calc(100dvh-10rem)] flex-col items-center gap-2.5 overflow-y-auto pb-1 [@media(max-height:500px)]:gap-1.5"
              style={{ bottom: "calc(max(1rem, env(safe-area-inset-bottom)) + 3.5rem)" }}
            >
              <RailButton
                label="Previous"
                onClick={goPrev}
                disabled={currentIndex <= 0}
                className="max-h-500:hidden"
              >
                <ChevronUp className="h-5 w-5" />
              </RailButton>
              <RailButton
                label="Next"
                onClick={goNext}
                disabled={!(hasMore || currentIndex < items.length - 1)}
                className="max-h-500:hidden"
              >
                <ChevronDown className="h-5 w-5" />
              </RailButton>
              {currentResolvedKind === "hls" && (
                <RailButton
                  label={railPlaying ? "Pause" : "Play"}
                  onClick={() => togglePlayRef.current?.()}
                >
                  {railPlaying ? <Pause className="h-5 w-5" /> : <Play className="h-5 w-5" />}
                </RailButton>
              )}
              <RailButton
                label={currentLiked ? "Unlike" : "Like"}
                onClick={() => onToggleLike(currentItem)}
                aria-pressed={currentLiked}
              >
                <Heart className={cn("h-5 w-5", currentLiked && "fill-red-500 text-red-500")} />
              </RailButton>
              <RailButton
                label={currentItem.is_live ? "Record live stream" : "Download"}
                onClick={() => void handleRailDownload()}
              >
                <Download className="h-5 w-5" />
              </RailButton>
              <RailButton
                label="Open source page"
                onClick={() => void openExternal(currentItem.url).catch(console.error)}
              >
                <ExternalLink className="h-5 w-5" />
              </RailButton>
              {onInfo && (
                <RailButton label="Details" onClick={() => onInfo(currentItem)}>
                  <ScanFace className="h-5 w-5" />
                </RailButton>
              )}
              {currentResolvedKind === "hls" && (
                <RailButton
                  label={muted === false ? "Mute" : "Unmute"}
                  aria-pressed={muted === false}
                  onClick={onToggleMute}
                >
                  {muted === false ? (
                    <Volume2 className="h-5 w-5" />
                  ) : (
                    <VolumeX className="h-5 w-5" />
                  )}
                </RailButton>
              )}
            </div>
          )}

          {!hasSwiped && (
            <div className="pointer-events-none absolute bottom-24 left-1/2 z-20 max-w-[85vw] -translate-x-1/2 whitespace-nowrap rounded-full border border-white/20 bg-black/75 px-4 py-2 text-sm text-white/85">
              Swipe right edge ↑↓ for next
            </div>
          )}

          {failedSourceIds.length > 0 && (
            <p className="absolute left-3 top-[max(3.5rem,env(safe-area-inset-top))] z-20 rounded bg-black/60 px-2 py-1 text-[11px] text-amber-200">
              Some sources failed to load
            </p>
          )}
        </>
      )}
    </div>
  );
}
