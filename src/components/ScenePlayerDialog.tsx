import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "react-hot-toast";
import {
  describePlaybackFailure,
  sceneMediaUrl,
  withoutLowQuality,
  isWebPlayableScene,
  isHttpMediaSrc,
  isVideoScene,
} from "@/lib/mediaUrl";
import { getAutoAdvanceTarget } from "@/lib/autoAdvance";
import { useWakeLock } from "@/lib/hooks/useWakeLock";
import {
  SKIP_SECONDS,
  formatSkipLabel,
  isDoubleTap,
  isScrub,
  swipeSeekTarget,
  tapZone,
  type TouchPoint,
} from "@/lib/playerGestures";
import { getCapabilities, hasLocalBackend } from "@/lib/runtime";
import { canSaveSceneToGallery, gallerySaveLabel } from "@/lib/saveGallery";
import { incognitoBlocks } from "@/lib/incognito";
import { api } from "@/lib/api/client";
import { HlsVideoPlayer } from "@/components/HlsVideoPlayer";
import { FrameThumbScrubber } from "@/components/FrameThumbScrubber";
import { PlaybackSpeedControl } from "@/components/PlaybackSpeedControl";
import { SubtitlePicker } from "@/components/SubtitlePicker";
import { vttBlobUrl } from "@/lib/subtitles";
import type { Scene, SubtitleTrack, WatchProgress } from "@/lib/types";
import { cn } from "@/lib/utils";
import { APP_FULLSCREEN_CLASS, usePlayerFullscreen } from "@/lib/hooks/usePlayerFullscreen";
import { useLandscapeFullscreenSuggest } from "@/lib/hooks/useLandscapeFullscreenSuggest";
import { ExtLink } from "@/components/ExtLink";
import { Button } from "@/components/ui/button";
import { formatDuration } from "@/components/SceneCard";
import { splitNotesWithTimestamps } from "@/lib/noteTimestamps";
import { clampFrameSeek, resolveFramePickerDuration } from "@/lib/frameThumbScrubber";
import {
  Camera,
  ChevronLeft,
  ChevronRight,
  Check,
  Clock,
  Maximize,
  Minimize,
  Pencil,
  Play,
  RotateCcw,
  X,
  Zap,
} from "lucide-react";

interface ScenePlayerDialogProps {
  scene: Scene | null;
  scenes?: Scene[];
  currentIndex?: number;
  open: boolean;
  onClose: () => void;
  onEdit?: (scene: Scene) => void;
  onNavigate?: (scene: Scene, index: number) => void;
}

function formatBytes(bytes?: number): string | null {
  if (bytes == null) return null;
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function ScenePlayerBody({
  scene,
  scenes,
  currentIndex,
  onClose,
  onEdit,
  onNavigate,
  videoRef,
  playbackRate,
  onPlaybackRateChange,
}: {
  scene: Scene;
  scenes?: Scene[];
  currentIndex?: number;
  onClose: () => void;
  onEdit?: (scene: Scene) => void;
  onNavigate?: (scene: Scene, index: number) => void;
  videoRef: React.RefObject<HTMLVideoElement | null>;
  playbackRate: number;
  onPlaybackRateChange: (rate: number) => void;
}) {
  const [detail, setDetail] = useState<Scene | null>(null);
  const caps = getCapabilities();
  // #26 watch-history tracking.
  const posRef = useRef(0);
  const durRef = useRef(0);
  const lastSavedRef = useRef(0);
  const [resume, setResume] = useState<WatchProgress | null>(null);
  // #24 auto-advance: fetch from settings alongside the watched threshold.
  const [autoAdvanceNext, setAutoAdvanceNext] = useState(false);
  // #28 mark watched toggle in player.
  const [isWatched, setIsWatched] = useState(false);
  // Q33: session screen-on toggle, initialized from the Settings default.
  const [keepScreenOn, setKeepScreenOn] = useState(false);
  const { supported: wakeLockSupported, held: wakeLockHeld } = useWakeLock(keepScreenOn);
  // #44: touch-gesture state (swipe-to-scrub, double-tap ±10s). Refs only —
  // gestures never preventDefault, so native controls keep working.
  const touchStartRef = useRef<TouchPoint | null>(null);
  const scrubStartTimeRef = useRef(0);
  const scrubbingRef = useRef(false);
  const lastTapRef = useRef<TouchPoint | null>(null);
  const [gestureHint, setGestureHint] = useState<string | null>(null);
  const hintTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [settingThumb, setSettingThumb] = useState(false);
  /** R13: dedicated scrubber for picking an arbitrary thumbnail frame. */
  const [pickingFrame, setPickingFrame] = useState(false);
  const [pickerSecs, setPickerSecs] = useState(0);
  const [pickerDuration, setPickerDuration] = useState(0);
  const [subtitleTracks, setSubtitleTracks] = useState<SubtitleTrack[]>([]);
  const [subtitleLang, setSubtitleLang] = useState("");
  const [subtitleSrc, setSubtitleSrc] = useState<string | undefined>();
  const [pickerSceneId, setPickerSceneId] = useState(scene.id);
  // Reset picker when the dialog navigates to another scene (render-time adjust).
  if (pickerSceneId !== scene.id) {
    setPickerSceneId(scene.id);
    setPickingFrame(false);
    setPickerSecs(0);
    setPickerDuration(0);
    setSubtitleTracks([]);
    setSubtitleLang("");
    setSubtitleSrc(undefined);
  }
  // Q40: fullscreen container (double-tap middle zone + action-bar button).
  const playerContainerRef = useRef<HTMLDivElement | null>(null);
  const fullscreen = usePlayerFullscreen(playerContainerRef);
  const isFullscreen = fullscreen.isFullscreen;
  // R08: rotate into landscape → offer fullscreen (session-dismissible).
  const landscapeFs = useLandscapeFullscreenSuggest(true, isFullscreen);

  function flashGestureHint(label: string) {
    setGestureHint(label);
    if (hintTimerRef.current) clearTimeout(hintTimerRef.current);
    hintTimerRef.current = setTimeout(() => setGestureHint(null), 700);
  }

  // Q40: double-tap the middle third (or the action-bar button) toggles
  // fullscreen. Shared hook: HTML Fullscreen API where it works, app-level
  // fullscreen + immersive Android window in the phone app.
  function toggleFullscreen() {
    flashGestureHint(isFullscreen ? "Exited fullscreen" : "Fullscreen");
    fullscreen.toggle();
  }

  useEffect(() => {
    return () => {
      if (hintTimerRef.current) clearTimeout(hintTimerRef.current);
    };
  }, []);

  function handleVideoTouchStart(e: React.TouchEvent) {
    if (e.touches.length !== 1) {
      touchStartRef.current = null;
      return;
    }
    const t = e.touches[0];
    // Event-handler timestamp (not render); Date.now is intentional here.
    // eslint-disable-next-line react-hooks/purity -- touch event handler
    touchStartRef.current = { x: t.clientX, y: t.clientY, t: Date.now() };
    const video = videoRef.current;
    scrubStartTimeRef.current = video ? video.currentTime : 0;
    scrubbingRef.current = false;
  }

  function handleVideoTouchMove(e: React.TouchEvent) {
    const start = touchStartRef.current;
    const video = videoRef.current;
    if (!start || !video || e.touches.length !== 1) return;
    const t = e.touches[0];
    const dx = t.clientX - start.x;
    const dy = t.clientY - start.y;
    if (!scrubbingRef.current && !isScrub(dx, dy)) return;
    scrubbingRef.current = true;
    const width = e.currentTarget.clientWidth;
    const target = swipeSeekTarget(scrubStartTimeRef.current, dx, width, video.duration);
    try {
      video.currentTime = target;
    } catch {
      /* seek before metadata — ignore */
    }
    const delta = Math.round(target - scrubStartTimeRef.current);
    flashGestureHint(
      `${formatDuration(Math.floor(target))} (${delta >= 0 ? "+" : "−"}${Math.abs(delta)}s)`,
    );
  }

  function handleVideoTouchEnd(e: React.TouchEvent) {
    const start = touchStartRef.current;
    touchStartRef.current = null;
    if (scrubbingRef.current) {
      scrubbingRef.current = false;
      return;
    }
    const video = videoRef.current;
    if (!start || !video || e.changedTouches.length !== 1) return;
    const t = e.changedTouches[0];
    // eslint-disable-next-line react-hooks/purity -- touch event handler
    const end: TouchPoint = { x: t.clientX, y: t.clientY, t: Date.now() };
    const moved = Math.hypot(end.x - start.x, end.y - start.y);
    if (moved > 12 || end.t - start.t > 500) {
      lastTapRef.current = null;
      return;
    }
    if (isDoubleTap(lastTapRef.current, end)) {
      lastTapRef.current = null;
      const zone = tapZone(end.x, e.currentTarget.clientWidth);
      // Q40: middle-third double-tap toggles fullscreen; sides skip ±10s.
      if (zone === "middle") {
        toggleFullscreen();
        return;
      }
      const delta = zone === "left" ? -SKIP_SECONDS : SKIP_SECONDS;
      try {
        video.currentTime = Math.min(
          Number.isFinite(video.duration) ? video.duration : Infinity,
          Math.max(0, video.currentTime + delta),
        );
      } catch {
        /* ignore */
      }
      flashGestureHint(formatSkipLabel(delta));
    } else {
      lastTapRef.current = end;
    }
  }

  useEffect(() => {
    let cancelled = false;
    void api
      .getScene(scene.id)
      .then((data) => {
        if (!cancelled) setDetail(data);
      })
      .catch(console.error);
    // Offer resume when a meaningful position was stored. The cutoff follows
    // the watched threshold so "resume" and "watched" stay consistent.
    void Promise.all([
      api.getWatchProgress(scene.id).catch(() => null),
      api
        .getSettings()
        .catch(() => ({ watched_threshold: 0.9, auto_advance_next: false, keep_screen_on: false })),
    ]).then(([p, settings]) => {
      if (cancelled) return;
      setAutoAdvanceNext(settings.auto_advance_next ?? false);
      setKeepScreenOn(settings.keep_screen_on ?? false);
      if (!p) return;
      const threshold = settings.watched_threshold ?? 0.9;
      if (p.watched) setIsWatched(true);
      const cutoff = Math.min(0.99, Math.max(0.5, threshold));
      const resumable =
        p.position_secs > 10 &&
        (p.duration_secs <= 0 || p.position_secs < p.duration_secs * cutoff);
      if (resumable) setResume(p);
    });
    return () => {
      cancelled = true;
    };
  }, [scene.id]);

  useEffect(() => {
    let cancelled = false;
    void api
      .listSceneSubtitles(scene.id)
      .then((tracks) => {
        if (!cancelled) setSubtitleTracks(tracks);
      })
      .catch(() => {
        if (!cancelled) setSubtitleTracks([]);
      });
    return () => {
      cancelled = true;
    };
  }, [scene.id]);

  useEffect(() => {
    let cancelled = false;
    let blobUrl: string | undefined;
    if (!subtitleLang) {
      return;
    }
    void api
      .readSceneSubtitle(scene.id, subtitleLang)
      .then((vtt) => {
        if (cancelled) return;
        blobUrl = vttBlobUrl(vtt);
        setSubtitleSrc(blobUrl);
      })
      .catch(() => {
        if (!cancelled) setSubtitleSrc(undefined);
      });
    return () => {
      cancelled = true;
      if (blobUrl) URL.revokeObjectURL(blobUrl);
    };
  }, [scene.id, subtitleLang]);

  const data = detail ?? scene;
  const requestedSrc = sceneMediaUrl(data);
  const [lowFallback, setLowFallback] = useState<{ from: string; to: string } | null>(null);
  const mediaSrc =
    lowFallback && requestedSrc && lowFallback.from === requestedSrc
      ? lowFallback.to
      : requestedSrc;
  const [playbackError, setPlaybackError] = useState<string | null>(null);
  // eslint-disable-next-line react-hooks/set-state-in-effect
  useEffect(() => setPlaybackError(null), [requestedSrc]);
  const webPlayable = isWebPlayableScene(data) && mediaSrc;
  // Avoid crossOrigin on Android WebView when possible — it can blank playback on CORS hiccups.
  const useCors = isHttpMediaSrc(mediaSrc) && caps.localIpc;
  const fileSize = formatBytes(data.file_size);
  const hasDims = data.width != null && data.height != null && data.width > 0 && data.height > 0;
  // Narrowed inline in the footer below (scenes && ... && currentIndex != null
  // && onNavigate && ...) so no non-null assertions are needed there.

  const persist = useCallback(
    (position: number, duration: number) => {
      posRef.current = position;
      durRef.current = duration;
      lastSavedRef.current = Date.now();
      // R45: skip history writes while an incognito session is on (read at call time).
      if (incognitoBlocks("watch-progress")) return;
      void api.recordWatchProgress(scene.id, position, duration).catch(() => {});
    },
    [scene.id],
  );

  function handleTimeUpdate() {
    const el = videoRef.current;
    if (!el || !Number.isFinite(el.currentTime)) return;
    const now = Date.now();
    if (now - lastSavedRef.current > 5000 && Math.abs(el.currentTime - posRef.current) > 1) {
      persist(el.currentTime, Number.isFinite(el.duration) ? el.duration : 0);
    } else {
      posRef.current = el.currentTime;
      if (Number.isFinite(el.duration)) durRef.current = el.duration;
    }
  }

  function handlePause() {
    const el = videoRef.current;
    if (!el) return;
    persist(el.currentTime, Number.isFinite(el.duration) ? el.duration : durRef.current);
  }

  // Flush final position when the dialog closes / scene changes.
  useEffect(() => {
    return () => {
      if (posRef.current > 0 && !incognitoBlocks("watch-progress")) {
        void api.recordWatchProgress(scene.id, posRef.current, durRef.current).catch(() => {});
      }
    };
  }, [scene.id]);

  function resumePlayback() {
    const el = videoRef.current;
    if (el && resume) {
      try {
        el.currentTime = resume.position_secs;
      } catch {
        /* seek before metadata — timeupdate will catch up */
      }
      void el.play().catch(() => {});
    }
    posRef.current = resume?.position_secs ?? 0;
    setResume(null);
  }

  function seekToNoteTimestamp(seconds: number) {
    const el = videoRef.current;
    if (!el) return;
    try {
      el.currentTime = seconds;
    } catch {
      /* seek before metadata */
    }
    flashGestureHint(formatDuration(seconds));
    void el.play().catch(() => {});
  }

  function syncPickerDuration(el: HTMLVideoElement | null) {
    const next = resolveFramePickerDuration(
      el && Number.isFinite(el.duration) ? el.duration : undefined,
      data.duration,
    );
    setPickerDuration(next);
    return next;
  }

  function openFramePicker() {
    const el = videoRef.current;
    if (!el || !data.path) return;
    el.pause();
    const duration = syncPickerDuration(el);
    const at = clampFrameSeek(
      Number.isFinite(el.currentTime) ? el.currentTime : 0,
      duration || Number.POSITIVE_INFINITY,
    );
    setPickerSecs(at);
    setPickingFrame(true);
  }

  function seekFramePicker(seconds: number) {
    const el = videoRef.current;
    const duration = syncPickerDuration(el);
    const at = clampFrameSeek(seconds, duration || Number.POSITIVE_INFINITY);
    setPickerSecs(at);
    if (!el) return;
    try {
      el.currentTime = at;
    } catch {
      /* seek before metadata */
    }
  }

  async function captureFrameAsThumb(positionSecs?: number) {
    const el = videoRef.current;
    if (!el || !data.path) return;
    const position =
      positionSecs != null ? positionSecs : Number.isFinite(el.currentTime) ? el.currentTime : 0;
    setSettingThumb(true);
    try {
      const updated = await api.setSceneThumbFromFrame(data.id, position);
      setDetail(updated);
      setPickingFrame(false);
      toast.success("Thumbnail updated from selected frame");
    } catch (e) {
      toast.error(e instanceof Error ? e.message : "Could not set thumbnail");
    } finally {
      setSettingThumb(false);
    }
  }

  const noteSegments = splitNotesWithTimestamps(data.notes);

  return (
    <>
      <div className="flex shrink-0 items-center justify-between gap-2 px-4 pt-safe-top pb-2">
        <h3 className="text-lg font-semibold leading-snug line-clamp-2">{data.title}</h3>
        <div className="flex shrink-0 items-center gap-1">
          {onEdit && (
            <button
              type="button"
              onClick={() => onEdit(data)}
              className="flex min-h-11 min-w-11 items-center justify-center rounded hover:bg-[var(--color-muted)]"
              aria-label="Edit scene"
            >
              <Pencil className="h-4 w-4" />
            </button>
          )}
          <button
            type="button"
            onClick={async () => {
              const next = !isWatched;
              try {
                await api.markWatched([scene.id], next);
                setIsWatched(next);
              } catch (e) {
                console.error("markWatched failed:", e);
              }
            }}
            className="flex min-h-11 min-w-11 items-center justify-center rounded hover:bg-[var(--color-muted)]"
            aria-label={isWatched ? "Mark as unwatched" : "Mark as watched"}
            title={isWatched ? "Mark as unwatched" : "Mark as watched"}
          >
            {isWatched ? <Check className="h-4 w-4" /> : <Clock className="h-4 w-4" />}
            <kbd className="ml-1 hidden sm:inline-block rounded border border-[var(--color-border)] bg-[var(--color-muted)] px-1 font-mono text-[8px] text-[var(--color-muted-foreground)]">
              W
            </kbd>
          </button>
          <button
            type="button"
            onClick={() => setKeepScreenOn((v) => !v)}
            disabled={!wakeLockSupported}
            className="flex min-h-11 min-w-11 items-center justify-center rounded hover:bg-[var(--color-muted)] disabled:cursor-not-allowed disabled:opacity-40"
            aria-label={keepScreenOn ? "Allow screen to sleep" : "Keep screen on"}
            aria-pressed={keepScreenOn}
            title={
              wakeLockSupported
                ? keepScreenOn
                  ? `Keep screen on (lock held: ${wakeLockHeld ? "yes" : "requesting…"})`
                  : "Keep screen on while playing"
                : "Screen wake lock not supported on this device"
            }
          >
            <Zap className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={toggleFullscreen}
            className="flex min-h-11 min-w-11 items-center justify-center rounded hover:bg-[var(--color-muted)]"
            aria-label={isFullscreen ? "Exit fullscreen" : "Enter fullscreen"}
            aria-pressed={isFullscreen}
            title="Toggle fullscreen (or double-tap the video)"
          >
            {isFullscreen ? <Minimize className="h-4 w-4" /> : <Maximize className="h-4 w-4" />}
          </button>
          <button
            type="button"
            onClick={onClose}
            className="flex min-h-11 min-w-11 items-center justify-center rounded hover:bg-[var(--color-muted)]"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
            <kbd className="ml-1 hidden sm:inline-block rounded border border-[var(--color-border)] bg-[var(--color-muted)] px-1 font-mono text-[8px] text-[var(--color-muted-foreground)]">
              Esc
            </kbd>
          </button>
        </div>
      </div>

      {/* Scroll body — the ONLY scroller in the dialog. flex-1 + min-h-0 is
          load-bearing: without min-h-0 a flex child refuses to shrink below its
          content size and pushes the pinned footer out of view (the original
          "hidden buttons" bug on Android edge-to-edge). Do not "simplify". */}
      <div className="flex-1 min-h-0 overflow-y-auto overscroll-contain px-4 pb-4">
        {landscapeFs.showSuggest && !isFullscreen && (
          <div
            className="mb-3 flex flex-wrap items-center gap-2 rounded-md border border-[var(--color-primary)]/40 bg-[var(--color-primary)]/10 px-3 py-2"
            role="status"
          >
            <p className="text-sm">Landscape detected — go fullscreen?</p>
            <div className="flex-1" />
            <Button
              size="sm"
              className="min-h-11"
              onClick={() => landscapeFs.accept(toggleFullscreen)}
            >
              Fullscreen
            </Button>
            <Button size="sm" variant="ghost" className="min-h-11" onClick={landscapeFs.dismiss}>
              Not now
            </Button>
          </div>
        )}
        {resume && (
          <div className="mb-3 flex flex-wrap items-center gap-2 rounded-md border border-[var(--color-primary)]/40 bg-[var(--color-primary)]/10 px-3 py-2">
            <p className="text-sm">
              Resume from {formatDuration(Math.floor(resume.position_secs))}?
            </p>
            <div className="flex-1" />
            <Button size="sm" className="min-h-11" onClick={resumePlayback}>
              <Play className="h-3.5 w-3.5" />
              Resume
            </Button>
            <Button
              size="sm"
              variant="outline"
              className="min-h-11"
              onClick={() => setResume(null)}
            >
              <RotateCcw className="h-3.5 w-3.5" />
              Start over
            </Button>
          </div>
        )}

        {webPlayable ? (
          <div
            ref={playerContainerRef}
            className={cn(
              "relative touch-pan-y select-none",
              fullscreen.appFullscreen && APP_FULLSCREEN_CLASS,
            )}
            onTouchStart={handleVideoTouchStart}
            onTouchMove={handleVideoTouchMove}
            onTouchEnd={handleVideoTouchEnd}
          >
            <HlsVideoPlayer
              ref={videoRef}
              src={mediaSrc}
              key={mediaSrc}
              fullscreenButton={false}
              subtitleSrc={subtitleLang ? subtitleSrc : undefined}
              subtitleLang={subtitleLang || undefined}
              subtitleLabel={
                subtitleTracks.find((t) => t.id === subtitleLang)?.label ?? subtitleLang
              }
              controls
              playsInline
              preload="metadata"
              playbackRate={playbackRate}
              crossOrigin={useCors ? "anonymous" : undefined}
              className={
                hasDims
                  ? "max-h-[min(52dvh,26rem)] w-full rounded-md bg-black object-contain"
                  : "aspect-video max-h-[min(52dvh,26rem)] w-full rounded-md bg-black object-contain"
              }
              style={hasDims ? { aspectRatio: `${data.width} / ${data.height}` } : undefined}
              onTimeUpdate={handleTimeUpdate}
              onPause={handlePause}
              onEnded={() => {
                const target = getAutoAdvanceTarget(scenes, currentIndex, autoAdvanceNext);
                if (target && onNavigate) {
                  toast.success(`Up next: ${target.scene.title}`, { duration: 3000 });
                  onNavigate(target.scene, target.index);
                }
              }}
              onError={(mediaError: MediaError | null) => {
                if (requestedSrc && requestedSrc.includes("quality=low") && !lowFallback) {
                  setLowFallback({ from: requestedSrc, to: withoutLowQuality(requestedSrc) });
                  return;
                }
                if (mediaError) {
                  console.error("Video playback failed", mediaSrc, mediaError);
                  void describePlaybackFailure(mediaSrc).then(setPlaybackError);
                }
              }}
            />
            {playbackError && (
              <div className="absolute inset-0 flex flex-col items-center justify-center gap-2 rounded-md bg-black/80 p-4 text-center">
                <p className="text-sm text-white">{playbackError}</p>
                {(caps.localIpc || hasLocalBackend()) && data.path && (
                  <Button
                    size="sm"
                    onClick={() => void api.openSceneWithDefault(data.id).catch(console.error)}
                  >
                    Open with system player
                  </Button>
                )}
                {canSaveSceneToGallery() && data.path && (
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() =>
                      void api
                        .saveSceneToGallery(data.id)
                        .then((result) => toast.success(`Saved ${result.display_name}`))
                        .catch((e) =>
                          toast.error(e instanceof Error ? e.message : "Could not save to Movies"),
                        )
                    }
                  >
                    {gallerySaveLabel(data)}
                  </Button>
                )}
              </div>
            )}
            {gestureHint && (
              <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
                <span className="rounded-md bg-black/70 px-3 py-1.5 text-sm font-medium text-white">
                  {gestureHint}
                </span>
              </div>
            )}
          </div>
        ) : (
          <div className="space-y-3 rounded-md border border-[var(--color-border)] bg-[var(--color-muted)] p-3">
            <p className="text-sm text-[var(--color-muted-foreground)]">
              {data.path
                ? isVideoScene(data)
                  ? "This container (e.g. MKV/AVI) often cannot play in the in-app player."
                  : "This file format may not play in the browser."
                : "No media file path for this scene."}
            </p>
            {(caps.localIpc || hasLocalBackend()) && data.path && (
              <Button
                variant="default"
                onClick={() => void api.openSceneWithDefault(data.id).catch(console.error)}
              >
                Open with system player
              </Button>
            )}
            {canSaveSceneToGallery() && data.path && (
              <Button
                variant="outline"
                onClick={() =>
                  void api
                    .saveSceneToGallery(data.id)
                    .then((result) => toast.success(`Saved ${result.display_name}`))
                    .catch((e) =>
                      toast.error(e instanceof Error ? e.message : "Could not save to Movies"),
                    )
                }
              >
                {gallerySaveLabel(data)}
              </Button>
            )}
          </div>
        )}

        {pickingFrame && webPlayable && data.path && (caps.localIpc || hasLocalBackend()) && (
          <div className="mt-3">
            <FrameThumbScrubber
              durationSecs={pickerDuration}
              valueSecs={pickerSecs}
              confirming={settingThumb}
              onChange={seekFramePicker}
              onConfirm={() => void captureFrameAsThumb(pickerSecs)}
              onCancel={() => setPickingFrame(false)}
            />
          </div>
        )}

        <dl className="mt-4 space-y-2 text-sm">
          {data.performers.length > 0 && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Performers</dt>
              <dd>{data.performers.join(", ")}</dd>
            </div>
          )}
          {data.channel && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Channel</dt>
              <dd>{data.channel}</dd>
            </div>
          )}
          {data.tags.length > 0 && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Tags</dt>
              <dd className="mt-1 flex flex-wrap gap-1">
                {data.tags.map((tag) => (
                  <span
                    key={tag}
                    className="rounded bg-[var(--color-secondary)] px-1.5 py-0.5 text-xs"
                  >
                    {tag}
                  </span>
                ))}
              </dd>
            </div>
          )}
          {data.studio_name && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Studio</dt>
              <dd>{data.studio_name}</dd>
            </div>
          )}
          {noteSegments.length > 0 && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Notes</dt>
              <dd className="whitespace-pre-wrap text-xs">
                {noteSegments.map((seg, i) =>
                  seg.type === "timestamp" ? (
                    <button
                      key={`${seg.seconds}-${i}`}
                      type="button"
                      className="mx-0.5 inline rounded bg-[var(--color-primary)]/15 px-1 py-0.5 font-mono text-[var(--color-primary)] hover:bg-[var(--color-primary)]/25"
                      onClick={() => seekToNoteTimestamp(seg.seconds)}
                      title={`Seek to ${seg.label}`}
                    >
                      {seg.text}
                    </button>
                  ) : (
                    <span key={`t-${i}`}>{seg.text}</span>
                  ),
                )}
              </dd>
            </div>
          )}
          {data.date && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Date</dt>
              <dd>{data.date}</dd>
            </div>
          )}
          {fileSize && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">File size</dt>
              <dd>{fileSize}</dd>
            </div>
          )}
          {data.width != null && data.height != null && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Resolution</dt>
              <dd>
                {data.width}×{data.height}
              </dd>
            </div>
          )}
          {data.source_url && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Source</dt>
              <dd className="break-all">
                <ExtLink href={data.source_url}>{data.source_url}</ExtLink>
              </dd>
            </div>
          )}
          {data.path && (
            <div>
              <dt className="text-xs text-[var(--color-muted-foreground)]">Path</dt>
              <dd className="break-all font-mono text-xs text-[var(--color-muted-foreground)]">
                {data.path}
              </dd>
            </div>
          )}
        </dl>
      </div>

      <div className="shrink-0 space-y-2 border-t border-[var(--color-border)] px-4 pt-2 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
        {webPlayable && (
          <PlaybackSpeedControl value={playbackRate} onChange={onPlaybackRateChange} />
        )}
        {webPlayable && (
          <SubtitlePicker tracks={subtitleTracks} value={subtitleLang} onChange={setSubtitleLang} />
        )}
        {scenes && scenes.length > 1 && currentIndex != null && onNavigate && (
          <div className="flex items-center justify-between gap-2">
            <Button
              variant="ghost"
              size="sm"
              disabled={currentIndex <= 0}
              onClick={() => onNavigate(scenes[currentIndex - 1], currentIndex - 1)}
              className="min-h-11"
              aria-label="Previous scene (ArrowLeft)"
            >
              <ChevronLeft className="h-4 w-4" />
              Previous
            </Button>
            <div className="hidden items-center gap-2 text-xs text-[var(--color-muted-foreground)] sm:flex">
              <kbd className="inline-flex h-5 min-w-[20px] items-center justify-center rounded border border-[var(--color-border)] bg-[var(--color-muted)] px-1 font-mono text-[10px]">
                ← →
              </kbd>
              <kbd className="inline-flex h-5 min-w-[20px] items-center justify-center rounded border border-[var(--color-border)] bg-[var(--color-muted)] px-1 font-mono text-[10px]">
                Space
              </kbd>
              <kbd className="inline-flex h-5 min-w-[20px] items-center justify-center rounded border border-[var(--color-border)] bg-[var(--color-muted)] px-1 font-mono text-[10px]">
                W
              </kbd>
            </div>
            <span className="text-xs text-[var(--color-muted-foreground)]">
              {currentIndex + 1} / {scenes.length}
            </span>
            <Button
              variant="ghost"
              size="sm"
              disabled={currentIndex >= scenes.length - 1}
              onClick={() => onNavigate(scenes[currentIndex + 1], currentIndex + 1)}
              className="min-h-11"
              aria-label="Next scene (ArrowRight)"
            >
              Next
              <ChevronRight className="h-4 w-4" />
            </Button>
          </div>
        )}
        <div className="flex flex-wrap justify-end gap-2">
          {webPlayable && data.path && (caps.localIpc || hasLocalBackend()) && (
            <Button
              variant={pickingFrame ? "default" : "outline"}
              onClick={() => {
                if (pickingFrame) {
                  setPickingFrame(false);
                  return;
                }
                openFramePicker();
              }}
              disabled={settingThumb}
              className="min-h-11"
              title="Open a scrubber to pick any frame as the scene thumbnail"
              aria-pressed={pickingFrame}
            >
              <Camera className="h-3.5 w-3.5" />
              {pickingFrame ? "Close frame picker" : "Select frame"}
            </Button>
          )}
          {canSaveSceneToGallery() && data.path && (
            <Button
              variant="outline"
              className="min-h-11"
              onClick={() =>
                void api
                  .saveSceneToGallery(data.id)
                  .then((result) => toast.success(`Saved ${result.display_name}`))
                  .catch((e) =>
                    toast.error(e instanceof Error ? e.message : "Could not save to Movies"),
                  )
              }
            >
              {gallerySaveLabel(data)}
            </Button>
          )}
          {onEdit && (
            <Button
              variant="outline"
              onClick={() => onEdit(data)}
              className="min-h-11 min-w-[5.5rem]"
            >
              <Pencil className="h-3.5 w-3.5" />
              Edit
            </Button>
          )}
          <Button variant="outline" onClick={onClose} className="min-h-11 min-w-[5.5rem]">
            Close
          </Button>
        </div>
      </div>
    </>
  );
}

export function ScenePlayerDialog({
  scene,
  scenes,
  currentIndex,
  open,
  onClose,
  onEdit,
  onNavigate,
}: ScenePlayerDialogProps) {
  const videoRef = useRef<HTMLVideoElement>(null);
  // Held above ScenePlayerBody so Next/Previous keeps the chosen rate (body remounts on scene.id).
  const [playbackRate, setPlaybackRate] = useState(1);

  useEffect(() => {
    if (!open || !scenes || currentIndex == null) return;
    const idx = currentIndex;
    const list = scenes;
    if (!onNavigate) return;
    const nav = onNavigate;
    function handleKey(e: KeyboardEvent) {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement ||
        e.target instanceof HTMLButtonElement
      ) {
        return;
      }
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        if (idx > 0) {
          nav(list[idx - 1], idx - 1);
        }
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        if (idx < list.length - 1) {
          nav(list[idx + 1], idx + 1);
        }
      }
    }
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [open, scenes, currentIndex, onNavigate]);

  // #23 spacebar play/pause — uses the lifted video ref instead of a fragile DOM query.
  useEffect(() => {
    if (!open) return;
    function handleSpace(e: KeyboardEvent) {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement ||
        e.target instanceof HTMLButtonElement
      ) {
        return;
      }
      if (e.key !== " " && e.key !== "Spacebar") return;
      const video = videoRef.current;
      if (!video) return;
      e.preventDefault();
      if (video.paused) {
        video.play().catch(() => {});
      } else {
        video.pause();
      }
    }
    window.addEventListener("keydown", handleSpace);
    return () => window.removeEventListener("keydown", handleSpace);
  }, [open]);

  if (!open || !scene) return null;

  return (
    <div className="fixed inset-0 z-[100] flex items-end justify-center bg-black/80 p-0 sm:items-center sm:p-4">
      <div
        role="dialog"
        aria-modal="true"
        className="flex max-h-[92dvh] w-full max-w-4xl flex-col overflow-hidden rounded-t-xl border border-[var(--color-border)] bg-[var(--color-card)] shadow-xl sm:rounded-lg"
      >
        <ScenePlayerBody
          key={scene.id}
          scene={scene}
          scenes={scenes}
          currentIndex={currentIndex}
          videoRef={videoRef}
          playbackRate={playbackRate}
          onPlaybackRateChange={setPlaybackRate}
          onClose={onClose}
          onEdit={onEdit}
          onNavigate={onNavigate}
        />
      </div>
    </div>
  );
}
