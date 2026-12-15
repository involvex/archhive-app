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

function performerSlug(item: MediaItem): string {
  return item.channel ?? item.performers[0] ?? item.title;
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
  muted: boolean;
  liked: boolean;
  onToggleLike: (item: MediaItem) => void;
  onRetryResolve: (item: MediaItem) => void;
  onInfo?: (item: MediaItem) => void;
}

function SwipeCard({
  item,
  resolved,
  isCurrent,
  muted,
  liked,
  onToggleLike,
  onRetryResolve,
  onInfo,
}: SwipeCardProps) {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [videoError, setVideoError] = useState("");

  // Feed-level mute applies to the companion split-audio element too:
  // HlsVideoPlayer syncs volume changes from the video element.
  useEffect(() => {
    const video = videoRef.current;
    if (video) video.muted = muted;
  }, [muted, resolved?.streamUrl]);

  const togglePlay = useCallback(() => {
    const video = videoRef.current;
    if (!video) return;
    if (video.paused) {
      void video.play().catch(() => setPlaying(false));
    } else {
      video.pause();
    }
  }, []);

  const handleDownload = useCallback(async () => {
    try {
      if (item.is_live) {
        await api.recordLivestream(item.url, RECORD_DEFAULT_SECS);
        toast.success("Recording queued (15 min) — see Downloads");
      } else {
        await api.queueDownload(item.url, item.site_id, item.title);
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
  }, [item]);

  const slug = performerSlug(item);
  const liveSite =
    item.site_id === "chaturbate" || item.site_id === "stripchat" ? item.site_id : null;

  return (
    <div className="relative h-full w-full overflow-hidden bg-black">
      {/* Media surface */}
      {isCurrent && resolved?.kind === "hls" && resolved.streamUrl ? (
        <div
          role="button"
          aria-label={playing ? "Pause video" : "Play video"}
          tabIndex={0}
          className="absolute inset-0 h-full w-full cursor-pointer"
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
            className="h-full w-full object-cover"
            onPlay={() => setPlaying(true)}
            onPause={() => setPlaying(false)}
            onError={(mediaError) => {
              setPlaying(false);
              setVideoError(mediaError?.code === 4 ? STREAM_URL_EXPIRED_ERROR : "Playback failed.");
            }}
          />
        </div>
      ) : isCurrent && resolved?.kind === "embed" && resolved.embedUrl ? (
        <iframe
          src={resolved.embedUrl}
          className="absolute inset-0 h-full w-full border-0"
          style={{ touchAction: "manipulation" }}
          title={`${item.title} live stream`}
          allow="autoplay; encrypted-media; fullscreen; picture-in-picture"
          allowFullScreen
        />
      ) : (
        <>
          {item.thumbnail ? (
            <img
              src={item.thumbnail}
              alt=""
              className="absolute inset-0 h-full w-full object-cover"
              draggable={false}
            />
          ) : (
            <div className="absolute inset-0 flex items-center justify-center bg-[var(--color-muted)] text-[var(--color-muted-foreground)]">
              <ScanFace className="h-16 w-16 opacity-40" />
            </div>
          )}
          <div className="absolute inset-0 bg-gradient-to-t from-black/70 via-transparent to-black/40" />
        </>
      )}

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

      {/* LIVE badge */}
      {item.is_live && (
        <span className="absolute left-3 top-[max(3.5rem,env(safe-area-inset-top))] flex items-center gap-1 rounded bg-red-600 px-1.5 py-0.5 text-[11px] font-bold text-white">
          <CircleDot className="h-3 w-3" />
          LIVE
          {item.viewers != null && item.viewers > 0 ? ` · ${formatViewers(item.viewers)}` : ""}
        </span>
      )}

      {/* Right rail actions — above swipe zone, taps never start a drag */}
      {isCurrent && (
        <div className="absolute bottom-24 right-2 z-20 flex flex-col items-center gap-4">
          {resolved?.kind === "hls" && (
            <RailButton label={playing ? "Pause" : "Play"} onClick={togglePlay}>
              {playing ? <Pause className="h-6 w-6" /> : <Play className="h-6 w-6" />}
            </RailButton>
          )}
          <RailButton
            label={liked ? "Unlike" : "Like"}
            onClick={() => onToggleLike(item)}
            aria-pressed={liked}
          >
            <Heart className={cn("h-6 w-6", liked && "fill-red-500 text-red-500")} />
          </RailButton>
          <RailButton
            label={item.is_live ? "Record live stream" : "Download"}
            onClick={() => void handleDownload()}
          >
            <Download className="h-6 w-6" />
          </RailButton>
          <RailButton
            label="Open source page"
            onClick={() => void openExternal(item.url).catch(console.error)}
          >
            <ExternalLink className="h-6 w-6" />
          </RailButton>
          {onInfo && (
            <RailButton label="Details" onClick={() => onInfo(item)}>
              <ScanFace className="h-6 w-6" />
            </RailButton>
          )}
        </div>
      )}

      {/* Bottom-left metadata */}
      <div className="pointer-events-none absolute bottom-0 left-0 right-20 p-4 pb-[max(1.25rem,env(safe-area-inset-bottom))] text-white">
        {liveSite && slug ? (
          <Link
            to="/live/$site/$slug"
            search={{ fromSearch: "0", searchQuery: "", roomUrl: item.url }}
            params={{ site: liveSite, slug }}
            className="pointer-events-auto text-base font-bold underline-offset-2 hover:underline"
          >
            @{slug}
          </Link>
        ) : (
          <p className="text-base font-bold">{item.performers[0] ?? item.title}</p>
        )}
        <p className="mt-0.5 line-clamp-2 text-sm text-white/90">{item.title}</p>
        {item.tags.length > 0 && (
          <div className="mt-1.5 flex flex-wrap gap-1">
            {item.tags.slice(0, 6).map((tag) => (
              <span
                key={tag}
                className="rounded-full bg-white/15 px-2 py-0.5 text-[11px] text-white/90"
              >
                {tag}
              </span>
            ))}
          </div>
        )}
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
      className="flex h-12 w-12 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm transition hover:bg-black/75 active:scale-95"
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
  const [muted, setMuted] = useState(true);
  const onToggleMute = useCallback(() => setMuted((m) => !m), []);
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
      if (Math.abs(deltaY) > 10) commit(deltaY);
    },
    [commit],
  );

  const onPointerCancel = useCallback(() => {
    dragRef.current = null;
    setDragOffset(null);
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
          <Button
            variant="ghost"
            size="icon"
            aria-label={muted ? "Unmute" : "Mute"}
            aria-pressed={!muted}
            onClick={onToggleMute}
            className="h-11 w-11 rounded-full bg-black/55 text-white hover:bg-black/75"
          >
            {muted ? <VolumeX className="h-5 w-5" /> : <Volume2 className="h-5 w-5" />}
          </Button>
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
                  liked={likedIds.includes(swipeItemKey(item))}
                  onToggleLike={onToggleLike}
                  onRetryResolve={retryResolve}
                  onInfo={onInfo}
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

          {/* Right-edge swipe zone (prototype) — must stay a *live* hit target
              above the embed iframe (touches inside an iframe never reach the
              parent, which is the whole reason the prototype uses a zone).
              Gesture handlers live on the root and receive bubbled events from
              here; rail buttons (z-20) sit above and exclude drags via closest(). */}
          <div
            aria-hidden="true"
            data-testid="swipe-zone"
            className="absolute right-0 top-0 z-10 h-full w-[65px]"
            style={{ touchAction: "none" }}
          />

          {/* Prev / Next affordances (desktop + discoverability) */}
          <div className="absolute bottom-[max(1rem,env(safe-area-inset-bottom))] left-1/2 z-20 flex -translate-x-1/2 gap-2">
            <Button
              variant="ghost"
              size="icon"
              aria-label="Previous"
              disabled={currentIndex <= 0}
              onClick={goPrev}
              className="h-11 w-11 rounded-full bg-black/55 text-white hover:bg-black/75 disabled:opacity-30"
            >
              <ChevronUp className="h-5 w-5" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Next"
              disabled={!hasMore && currentIndex >= items.length - 1}
              onClick={goNext}
              className="h-11 w-11 rounded-full bg-black/55 text-white hover:bg-black/75 disabled:opacity-30"
            >
              <ChevronDown className="h-5 w-5" />
            </Button>
          </div>

          {!hasSwiped && (
            <div className="pointer-events-none absolute bottom-24 left-1/2 z-20 -translate-x-1/2 rounded-full border border-white/20 bg-black/75 px-4 py-2 text-sm text-white/85">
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
