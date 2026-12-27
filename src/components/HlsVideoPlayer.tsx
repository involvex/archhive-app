import { forwardRef, useCallback, useEffect, useRef, useState, type Ref } from "react";
import { Maximize, Minimize, PictureInPicture2, VolumeX } from "lucide-react";
import { APP_FULLSCREEN_CLASS, usePlayerFullscreen } from "@/lib/hooks/usePlayerFullscreen";
import { cn } from "@/lib/utils";

export const STREAM_URL_EXPIRED_ERROR =
  "Playback failed — the stream URL may have expired. Tap Retry for a fresh one.";

export interface HlsVideoPlayerProps {
  src: string;
  /**
   * Optional separate audio-only HLS URL (Chaturbate/Stripchat live serve
   * split audio/video chunklists). Played in a hidden `<audio>` element kept
   * in sync with the video element (play/pause/volume), because browsers
   * can't mux two HLS URLs in one `<video>` tag.
   */
  audioSrc?: string;
  controls?: boolean;
  autoPlay?: boolean;
  playsInline?: boolean;
  preload?: "none" | "metadata" | "auto";
  className?: string;
  /** Classes for the outer wrapper div (e.g. flex centering for contain-fit). */
  wrapperClassName?: string;
  style?: React.CSSProperties;
  crossOrigin?: "anonymous" | "use-credentials";
  poster?: string;
  /** Show an explicit Picture-in-Picture control (HTML PiP API). */
  showPip?: boolean;
  /**
   * Show the player's own fullscreen button (works in the Android app, where
   * the native one is dead). Off when a parent manages fullscreen itself.
   */
  fullscreenButton?: boolean;
  /** HTMLMediaElement playback rate (default 1). Applied to video + companion audio. */
  playbackRate?: number;
  /**
   * Live sources (swipe feed, live rooms, live items in the URL player) seek to
   * the live edge when returning to the foreground. VOD (library scenes, Files)
   * resumes at the current `currentTime` — `seekable.end` is the duration there.
   */
  isLive?: boolean;
  onError?: (error: MediaError | null) => void;
  onTimeUpdate?: () => void;
  onPause?: () => void;
  onPlay?: () => void;
  onEnded?: () => void;
  /**
   * Fired whenever the element's effective mute state changes (autoplay
   * fallback to muted, the "Tap to unmute" pill, or parent-driven toggles).
   * Lets parents mirror real element state instead of guessing it.
   */
  onMutedChange?: (muted: boolean) => void;
  /** Blob or HTTP URL of the active WebVTT track (R33). */
  subtitleSrc?: string;
  subtitleLang?: string;
  subtitleLabel?: string;
}

function assignRef<T>(ref: Ref<T> | undefined, value: T | null) {
  if (!ref) return;
  if (typeof ref === "function") {
    ref(value);
  } else {
    ref.current = value;
  }
}

export const HlsVideoPlayer = forwardRef<HTMLVideoElement, HlsVideoPlayerProps>(
  (
    {
      src,
      audioSrc,
      controls = true,
      autoPlay = false,
      playsInline = true,
      preload = "metadata",
      className,
      wrapperClassName,
      style,
      crossOrigin,
      poster,
      showPip = true,
      fullscreenButton = true,
      playbackRate = 1,
      isLive = false,
      onError,
      onTimeUpdate,
      onPause,
      onPlay,
      onEnded,
      onMutedChange,
      subtitleSrc,
      subtitleLang,
      subtitleLabel,
    }: HlsVideoPlayerProps,
    ref: Ref<HTMLVideoElement>,
  ) => {
    const videoRef = useRef<HTMLVideoElement | null>(null);
    const audioRef = useRef<HTMLAudioElement | null>(null);
    const playbackRateRef = useRef(playbackRate);
    playbackRateRef.current = playbackRate;
    const hlsRef = useRef<import("hls.js").default | null>(null);
    const audioHlsRef = useRef<import("hls.js").default | null>(null);
    // Keep the error callback in a ref: the HLS loader effect must not depend
    // on the parent's callback identity. An inline `onError` arrow would
    // otherwise change `loadHls` on every parent render, which tears down and
    // recreates the hls.js instance — restarting the stream mid-playback.
    const onErrorRef = useRef(onError);
    useEffect(() => {
      onErrorRef.current = onError;
    }, [onError]);
    const lastSyncRef = useRef(0);
    /** True when playback should be running; background pauses must not clear it. */
    const wantPlayingRef = useRef(Boolean(autoPlay));
    const isLiveRef = useRef(isLive);
    isLiveRef.current = isLive;
    const [needsUnmute, setNeedsUnmute] = useState(false);
    const [pipAvailable, setPipAvailable] = useState(false);
    const containerRef = useRef<HTMLDivElement | null>(null);
    const fullscreen = usePlayerFullscreen(containerRef);

    const setVideoRef = useCallback(
      (node: HTMLVideoElement | null) => {
        videoRef.current = node;
        assignRef(ref, node);
        setPipAvailable(
          Boolean(
            node &&
            typeof node.requestPictureInPicture === "function" &&
            document.pictureInPictureEnabled,
          ),
        );
      },
      [ref],
    );

    const isHls = (() => {
      const lower = src.toLowerCase();
      // Loopback proxy URLs put the real path in ?url=...m3u8..., so pathname
      // is /api/media/proxy — check the full string, not just pathname.
      if (lower.includes(".m3u8")) return true;
      try {
        const path = new URL(src).pathname.toLowerCase();
        return path.endsWith(".m3u8") || path.includes(".m3u8/");
      } catch {
        return false;
      }
    })();

    const tryPlayWithAudio = useCallback(
      (video: HTMLVideoElement) => {
        video.muted = false;
        video.volume = 1;
        const audio = audioRef.current;
        if (audio) {
          audio.muted = false;
          audio.volume = 1;
        }
        void video.play().catch(() => {
          // Autoplay policy: start muted, prompt user to unmute.
          video.muted = true;
          if (audio) audio.muted = true;
          setNeedsUnmute(true);
          void video.play().catch(() => {});
          if (audio) void audio.play().catch(() => {});
        });
        if (audio && audioSrc) {
          void audio.play().catch(() => {});
        }
      },
      [audioSrc],
    );

    const loadHls = useCallback(
      async (video: HTMLVideoElement, url: string) => {
        if (hlsRef.current) {
          hlsRef.current.destroy();
          hlsRef.current = null;
        }

        try {
          const { default: Hls } = await import("hls.js");

          if (Hls.isSupported()) {
            const hls = new Hls({
              enableWorker: true,
              lowLatencyMode: true,
              capLevelToPlayerSize: true,
            });
            hlsRef.current = hls;
            hls.loadSource(url);
            hls.attachMedia(video);
            hls.on(Hls.Events.MANIFEST_PARSED, (_event, data) => {
              // Explicitly select an audio track when the master lists separate ones.
              if (data.audioTracks && data.audioTracks.length > 0) {
                const preferred = data.audioTracks.find((t) => t.default) ?? data.audioTracks[0];
                hls.audioTrack = preferred.id;
              }
              if (autoPlay) {
                tryPlayWithAudio(video);
              }
            });
            // Bounded recovery: a single failed segment/manifest fetch (403
            // from a rotated edge token, transient proxy hiccup) must not
            // freeze the stream on the poster forever. Network errors retry
            // the load; media errors attempt a recover; anything else is
            // surfaced to the parent (which can re-resolve a fresh URL).
            let networkRetries = 0;
            let mediaRetries = 0;
            hls.on(Hls.Events.ERROR, (_event, data) => {
              if (!data.fatal) return;
              if (data.type === Hls.ErrorTypes.NETWORK_ERROR && networkRetries < 3) {
                networkRetries += 1;
                hls.startLoad();
                return;
              }
              if (data.type === Hls.ErrorTypes.MEDIA_ERROR && mediaRetries < 2) {
                mediaRetries += 1;
                hls.recoverMediaError();
                return;
              }
              onErrorRef.current?.(null);
            });
          } else if (video.canPlayType("application/vnd.apple.mpegurl")) {
            // Safari native HLS fallback
            video.src = url;
            if (autoPlay) tryPlayWithAudio(video);
          } else {
            video.src = url;
            if (autoPlay) tryPlayWithAudio(video);
          }
        } catch {
          video.src = url;
          if (autoPlay) tryPlayWithAudio(video);
        }
      },
      [autoPlay, tryPlayWithAudio],
    );

    useEffect(() => {
      const video = videoRef.current;
      if (!video || !src) return;
      setNeedsUnmute(false);
      wantPlayingRef.current = Boolean(autoPlay);

      if (isHls) {
        void loadHls(video, src);
      } else {
        video.src = src;
        if (autoPlay) tryPlayWithAudio(video);
      }

      return () => {
        if (hlsRef.current) {
          hlsRef.current.destroy();
          hlsRef.current = null;
        }
      };
    }, [src, isHls, loadHls, autoPlay, tryPlayWithAudio]);

    const resumePlayback = useCallback(() => {
      if (document.visibilityState !== "visible") return;
      if (!wantPlayingRef.current) return;
      const video = videoRef.current;
      if (!video) return;
      const hls = hlsRef.current;
      if (hls) {
        try {
          hls.startLoad(-1);
        } catch {
          hls.startLoad();
        }
      }
      const audioHls = audioHlsRef.current;
      if (audioHls) {
        try {
          audioHls.startLoad(-1);
        } catch {
          audioHls.startLoad();
        }
      }
      // Live streams drift behind the edge while backgrounded. VOD must not
      // seek: `seekable.end` is the clip duration, so a background/return
      // would jump to the last second.
      if (isLiveRef.current) {
        try {
          const ranges = video.seekable;
          if (ranges && ranges.length > 0) {
            const end = ranges.end(ranges.length - 1);
            if (Number.isFinite(end) && end > 0 && end - video.currentTime > 1.5) {
              video.currentTime = Math.max(0, end - 0.25);
            }
          }
        } catch {
          /* live edge not seekable yet */
        }
      }
      void video.play().catch(() => {});
      const audio = audioRef.current;
      if (audio && audioSrc) void audio.play().catch(() => {});
    }, [audioSrc]);

    // Android WebView pauses <video> when the app is backgrounded or the
    // user briefly switches away. Nothing else restarts hls.js, so the last
    // frame stays frozen until we resume on return.
    useEffect(() => {
      const onVisible = () => {
        if (document.visibilityState === "visible") resumePlayback();
      };
      document.addEventListener("visibilitychange", onVisible);
      window.addEventListener("pageshow", onVisible);
      return () => {
        document.removeEventListener("visibilitychange", onVisible);
        window.removeEventListener("pageshow", onVisible);
      };
    }, [resumePlayback]);

    useEffect(() => {
      const video = videoRef.current;
      if (!video) return;
      const apply = () => {
        for (const track of Array.from(video.textTracks)) {
          track.mode = subtitleSrc ? "showing" : "disabled";
        }
      };
      apply();
      video.textTracks.addEventListener?.("addtrack", apply);
      return () => {
        video.textTracks.removeEventListener?.("addtrack", apply);
      };
    }, [subtitleSrc, src]);

    // Keep rate on video + companion audio; re-apply when src remounts (key={src}).
    useEffect(() => {
      const applyRate = () => {
        const rate = playbackRateRef.current;
        const video = videoRef.current;
        if (video && video.playbackRate !== rate) {
          video.playbackRate = rate;
        }
        const audio = audioRef.current;
        if (audio && audio.playbackRate !== rate) {
          audio.playbackRate = rate;
        }
      };
      applyRate();
      const video = videoRef.current;
      if (!video) return;
      video.addEventListener("loadedmetadata", applyRate);
      return () => video.removeEventListener("loadedmetadata", applyRate);
    }, [playbackRate, src, audioSrc]);

    // Separate audio track (split A/V live cams): hidden <audio> element with
    // its own hls.js instance, driven in lock-step with the video element.
    useEffect(() => {
      const audio = audioRef.current;
      if (!audio) return;
      if (audioHlsRef.current) {
        audioHlsRef.current.destroy();
        audioHlsRef.current = null;
      }
      if (!audioSrc) {
        audio.removeAttribute("src");
        audio.load();
        return;
      }
      const lower = audioSrc.toLowerCase();
      const audioIsHls = lower.includes(".m3u8");
      // Mirror the video element's current mute/volume at attach time.
      const video = videoRef.current;
      if (video) {
        audio.muted = video.muted;
        audio.volume = video.volume;
      }
      let cancelled = false;
      if (audioIsHls) {
        void import("hls.js")
          .then(({ default: Hls }) => {
            if (cancelled) return;
            if (Hls.isSupported()) {
              const hls = new Hls({ enableWorker: true, lowLatencyMode: true });
              audioHlsRef.current = hls;
              hls.loadSource(audioSrc);
              hls.attachMedia(audio);
            } else {
              audio.src = audioSrc;
            }
          })
          .catch(() => {
            if (!cancelled) audio.src = audioSrc;
          });
      } else {
        audio.src = audioSrc;
      }
      return () => {
        cancelled = true;
        if (audioHlsRef.current) {
          audioHlsRef.current.destroy();
          audioHlsRef.current = null;
        }
      };
    }, [audioSrc]);

    const syncAudio = useCallback((action: "play" | "pause" | "volume") => {
      const audio = audioRef.current;
      const video = videoRef.current;
      if (!audio || !video) return;
      if (action === "play") {
        audio.muted = video.muted;
        audio.volume = video.volume;
        void audio.play().catch(() => {});
      } else if (action === "pause") {
        audio.pause();
      } else {
        audio.muted = video.muted;
        audio.volume = video.volume;
      }
    }, []);

    // Live A/V drift correction (throttled): re-seek the audio element when it
    // drifts more than ~1.5s from the video element.
    const handleAudioSync = useCallback(() => {
      const audio = audioRef.current;
      const video = videoRef.current;
      if (!audio || !video || audio.paused || !audioSrc) return;
      const now = Date.now();
      if (now - lastSyncRef.current < 4000) return;
      lastSyncRef.current = now;
      const vt = video.currentTime;
      const at = audio.currentTime;
      if (Number.isFinite(vt) && Number.isFinite(at) && Math.abs(vt - at) > 1.5) {
        try {
          audio.currentTime = vt;
        } catch {
          /* live edge not seekable yet — ignore */
        }
      }
    }, [audioSrc]);

    const handleVideoError = (e: React.SyntheticEvent<HTMLVideoElement>) => {
      const mediaError = e.currentTarget.error;
      if (mediaError?.code === 4) {
        console.warn("[HlsVideoPlayer] stream URL expired", { src });
      }
      onError?.(mediaError);
    };

    const handleUnmute = () => {
      const video = videoRef.current;
      if (!video) return;
      video.muted = false;
      video.volume = 1;
      const audio = audioRef.current;
      if (audio) {
        audio.muted = false;
        audio.volume = 1;
        void audio.play().catch(() => {});
      }
      setNeedsUnmute(false);
      void video.play().catch(() => {});
    };

    const handlePip = async () => {
      const video = videoRef.current;
      if (!video) return;
      try {
        if (document.pictureInPictureElement === video) {
          await document.exitPictureInPicture();
        } else {
          await video.requestPictureInPicture();
        }
      } catch (e) {
        console.warn("[HlsVideoPlayer] PiP failed", e);
      }
    };

    return (
      <div
        ref={containerRef}
        className={cn(
          "relative size-full min-h-0",
          fullscreenButton && fullscreen.appFullscreen && APP_FULLSCREEN_CLASS,
          wrapperClassName,
        )}
      >
        <video
          ref={setVideoRef}
          key={src}
          // Progressive sources: set src on the element so playback works even if
          // the effect races. HLS must stay unset so hls.js owns attachment.
          src={isHls ? undefined : src}
          controls={controls}
          autoPlay={autoPlay}
          playsInline={playsInline}
          preload={preload}
          poster={poster}
          crossOrigin={crossOrigin}
          className={className}
          disablePictureInPicture={false}
          // Android WebView's own fullscreen button can't work (see
          // usePlayerFullscreen); ours replaces it.
          controlsList={fullscreen.hideNativeButton ? "nofullscreen" : undefined}
          // Keep native controls tappable on Android (avoid overlay stealing hits).
          style={{ touchAction: "manipulation", ...style }}
          onError={handleVideoError}
          onLoadedMetadata={() => {
            const video = videoRef.current;
            if (video) video.playbackRate = playbackRateRef.current;
            const audio = audioRef.current;
            if (audio) audio.playbackRate = playbackRateRef.current;
          }}
          onTimeUpdate={onTimeUpdate}
          onPause={() => {
            // System pause while hidden is not a user pause.
            if (document.visibilityState !== "hidden") {
              wantPlayingRef.current = false;
            }
            syncAudio("pause");
            onPause?.();
          }}
          onPlay={() => {
            wantPlayingRef.current = true;
            syncAudio("play");
            onPlay?.();
          }}
          onEnded={onEnded}
          onVolumeChange={() => {
            const video = videoRef.current;
            if (video && !video.muted && video.volume > 0) {
              setNeedsUnmute(false);
            }
            if (video) onMutedChange?.(video.muted || video.volume === 0);
            syncAudio("volume");
          }}
        >
          {subtitleSrc ? (
            <track
              kind="subtitles"
              src={subtitleSrc}
              srcLang={subtitleLang || "und"}
              label={subtitleLabel || subtitleLang || "Subtitles"}
              default
            />
          ) : (
            <track kind="captions" />
          )}
        </video>
        {/* Hidden companion audio for split A/V live streams. */}
        {audioSrc ? (
          <audio
            ref={(node) => {
              audioRef.current = node;
            }}
            key={audioSrc}
            preload="auto"
            playsInline
            className="hidden"
            aria-hidden="true"
            onTimeUpdate={handleAudioSync}
          />
        ) : null}

        {needsUnmute && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              handleUnmute();
            }}
            className="pointer-events-auto absolute bottom-14 left-1/2 z-10 flex min-h-11 -translate-x-1/2 items-center gap-2 rounded-full bg-black/80 px-4 py-2 text-sm text-white"
          >
            <VolumeX className="h-4 w-4" />
            Tap to unmute
          </button>
        )}

        {fullscreenButton && fullscreen.hideNativeButton && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              fullscreen.toggle();
            }}
            title={fullscreen.isFullscreen ? "Exit fullscreen" : "Fullscreen"}
            aria-label={fullscreen.isFullscreen ? "Exit fullscreen" : "Fullscreen"}
            className={cn(
              "pointer-events-auto absolute top-2 z-10 flex min-h-11 min-w-11 items-center justify-center rounded-md bg-black/70 p-2 text-white hover:bg-black/90",
              showPip && pipAvailable ? "right-14" : "right-2",
              fullscreen.appFullscreen && "top-[max(0.5rem,env(safe-area-inset-top))]",
            )}
          >
            {fullscreen.isFullscreen ? (
              <Minimize className="h-4 w-4" />
            ) : (
              <Maximize className="h-4 w-4" />
            )}
          </button>
        )}

        {showPip && pipAvailable && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              void handlePip();
            }}
            title="Picture in picture"
            aria-label="Picture in picture"
            className="pointer-events-auto absolute right-2 top-2 z-10 flex min-h-11 min-w-11 items-center justify-center rounded-md bg-black/70 p-2 text-white hover:bg-black/90"
          >
            <PictureInPicture2 className="h-4 w-4" />
          </button>
        )}
      </div>
    );
  },
);

HlsVideoPlayer.displayName = "HlsVideoPlayer";
