import { createFileRoute } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, isRoomOfflineError, safeMediaUrl } from "@/lib/api/client";
import { Button } from "@/components/ui/button";
import { ExtLink } from "@/components/ExtLink";
import { openExternal } from "@/lib/external";
import { HlsVideoPlayer, STREAM_URL_EXPIRED_ERROR } from "@/components/HlsVideoPlayer";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Radio,
  ArrowLeft,
  ExternalLink,
  AppWindow,
  ChevronLeft,
  ChevronRight,
  Copy,
  CircleDot,
} from "lucide-react";
import { toast } from "react-hot-toast";
import { Link, useNavigate } from "@tanstack/react-router";
import type { MediaItem } from "@/lib/types";

const RECORD_PRESETS = [
  { label: "5 min", secs: 5 * 60 },
  { label: "15 min", secs: 15 * 60 },
  { label: "30 min", secs: 30 * 60 },
  { label: "60 min", secs: 60 * 60 },
] as const;

export const Route = createFileRoute("/live/$site/$slug")({
  validateSearch: (search: Record<string, unknown>) => ({
    fromSearch: typeof search.fromSearch === "string" ? search.fromSearch : "0",
    searchQuery: typeof search.searchQuery === "string" ? search.searchQuery : "",
    // Real room URL from the listing item (needed for sites whose room URLs
    // aren't `https://{site}.com/{slug}/`, e.g. CamsFinder /model/{site}/{name}).
    roomUrl: typeof search.roomUrl === "string" ? search.roomUrl : "",
    // Listing HLS URL from the Stripchat grid. Played immediately; a player
    // error falls through to a fresh resolve instead of replaying this URL.
    streamUrl: typeof search.streamUrl === "string" ? search.streamUrl : "",
    country: typeof search.country === "string" ? search.country : "",
    category: typeof search.category === "string" ? search.category : "",
  }),
  component: LivePlayerPage,
});

const SITE_LABELS: Record<string, string> = {
  chaturbate: "Chaturbate",
  stripchat: "Stripchat",
  camsfinder: "CamsFinder",
};

/**
 * Get the chat URL for a live stream.
 * NOTE: Chaturbate/Stripchat room pages send `X-Frame-Options` / CSP
 * `frame-ancestors` headers, so they render blank inside an <iframe>.
 * Use this URL for an "open in browser" link, not an embedded frame.
 */
function getChatUrl(site: string, slug: string, roomUrl?: string): string {
  // Chaturbate chat is at the regular room URL, not the embed URL.
  // The embed URL (with embed_video_only=1) is for video-only playback.
  switch (site) {
    case "chaturbate":
      // Use the regular room URL for chat - this includes the chat interface
      return `https://chaturbate.com/${slug}/`;
    case "stripchat":
      return `https://stripchat.com/${slug}/`;
    case "camsfinder":
      // Prefer the exact model page when we know it; fall back to the
      // model search so the user can find the room.
      if (roomUrl) return roomUrl;
      return `https://www.camsfinder.com/models?search=${encodeURIComponent(slug)}`;
    default:
      return roomUrl ?? "";
  }
}

/**
 * Open the room in the native in-app viewer window (full site UI in a
 * secondary webview — bypasses X-Frame-Options, keeps cookies/age gates).
 * Falls back to the external browser when the viewer can't be created
 * (e.g. Android < 12L without multi-window support, non-Tauri LAN UI).
 */
function openInViewer(url: string): void {
  api.openInAppViewer(url).catch((viewerError) => {
    console.error("in-app viewer failed, opening browser instead:", viewerError);
    void openExternal(url).catch(console.error);
  });
}

/** Listing HLS URLs the live player may open directly. Other hosts stay on resolve. */
function trustedListingStream(value: unknown): string {
  const safe = safeMediaUrl(value);
  if (!safe) return "";
  try {
    const host = new URL(safe).hostname.toLowerCase();
    const allowed =
      host === "saawsedge.com" ||
      host.endsWith(".saawsedge.com") ||
      host === "doppiocdn.media" ||
      host.endsWith(".doppiocdn.media") ||
      host === "doppiocdn.com" ||
      host.endsWith(".doppiocdn.com");
    return allowed ? safe : "";
  } catch {
    return "";
  }
}

/** Copy a resolved stream/audio URL for use in an external player. */
function copyText(text: string, label: string): void {
  if (!navigator.clipboard?.writeText) {
    toast.error("Clipboard unavailable");
    return;
  }
  void navigator.clipboard
    .writeText(text)
    .then(() => toast.success(`${label} copied`))
    .catch(() => toast.error(`Could not copy ${label.toLowerCase()}`));
}

function LivePlayerPage() {
  const { site, slug } = Route.useParams();
  const search = Route.useSearch();
  const navigate = useNavigate();

  const [streamUrl, setStreamUrl] = useState("");
  const [audioUrl, setAudioUrl] = useState("");
  const [embedUrl, setEmbedUrl] = useState("");
  const [streamError, setStreamError] = useState("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [showChat, setShowChat] = useState(false);
  const [playlist, setPlaylist] = useState<MediaItem[]>([]);
  const [recordSecs, setRecordSecs] = useState(15 * 60);
  const [recording, setRecording] = useState(false);

  const roomUrl = search.roomUrl || `https://${site}.com/${slug}/`;

  const startRecord = useCallback(async () => {
    if (!streamUrl || recording) return;
    setRecording(true);
    try {
      await api.recordLivestream(roomUrl, recordSecs);
      toast.success(
        `Recording queued (${Math.round(recordSecs / 60)} min) — see Downloads to cancel or watch progress`,
      );
    } catch (e) {
      const msg = e instanceof Error ? e.message : "Failed to start recording";
      toast.error(msg.replace(/^site error:\s*/i, ""));
    } finally {
      setRecording(false);
    }
  }, [streamUrl, recording, roomUrl, recordSecs]);

  // Listing HLS is a one-shot fast path. After a player error, Retry, or a
  // room change that already consumed the listing URL, resolve a fresh URL.
  const preferResolveRef = useRef(false);
  const resolveSeq = useRef(0);

  const loadStream = useCallback(async () => {
    const seq = ++resolveSeq.current;
    setLoading(true);
    setError("");
    try {
      const listingStream = trustedListingStream(search.streamUrl);
      if (listingStream && !preferResolveRef.current) {
        setStreamUrl(listingStream);
        setAudioUrl("");
        setEmbedUrl("");
        setStreamError("");
        return;
      }
      // A failed listing URL must not stay on screen while resolve runs.
      setStreamUrl("");
      setAudioUrl("");
      // Prefer the real room URL from the listing; fall back to the generic
      // site+slug construction for deep links.
      const result = await api.resolveLivestream(roomUrl);
      if (seq !== resolveSeq.current) return;
      setStreamUrl(result.stream_url);
      setAudioUrl(result.audio_url);
      setEmbedUrl(result.embed_url);
      setStreamError(result.stream_error);
    } catch (e) {
      if (seq !== resolveSeq.current) return;
      setStreamUrl("");
      const msg = e instanceof Error ? e.message : "Failed to resolve stream";
      setError(msg.replace(/^site error:\s*/i, ""));
    } finally {
      if (seq === resolveSeq.current) setLoading(false);
    }
  }, [roomUrl, search.streamUrl]);

  // A live edge URL carries a short-lived session id: once it expires every
  // playlist/segment request fails and the player sits frozen on its poster.
  // Re-resolve a fresh URL automatically (bounded per room visit) instead of
  // waiting for the user to hit Retry.
  const autoRetriesRef = useRef(0);

  const retryStream = useCallback(() => {
    autoRetriesRef.current = 0;
    preferResolveRef.current = true;
    void loadStream();
  }, [loadStream]);

  const handlePlayerError = useCallback(
    (mediaError: MediaError | null) => {
      // Bounded auto-recovery first: a frozen/expired live URL needs a fresh
      // resolve. Only when the budget is spent do we surface the error.
      preferResolveRef.current = true;
      if (autoRetriesRef.current < 2) {
        autoRetriesRef.current += 1;
        void loadStream();
        return;
      }
      setError(mediaError?.code === 4 ? STREAM_URL_EXPIRED_ERROR : "Playback failed.");
    },
    [loadStream],
  );

  const loadPlaylist = useCallback(async () => {
    try {
      const kind = search.fromSearch === "1" ? "search" : "livestream";
      const query = search.fromSearch === "1" ? search.searchQuery : "";
      const filters =
        site === "stripchat" && search.fromSearch !== "1"
          ? {
              tag: search.category === "men" ? "men" : "girls",
              country: search.country || undefined,
            }
          : undefined;
      const result = await api.browse(
        site,
        kind as "livestream" | "search",
        query,
        1,
        undefined,
        filters,
      );
      setPlaylist(result.items);
    } catch (e) {
      console.error("[live] loadPlaylist failed:", e);
    }
  }, [site, search.fromSearch, search.searchQuery, search.category, search.country]);

  useEffect(() => {
    // A new room gets a fresh automatic-recovery budget and may use its
    // listing stream URL once before falling back to resolve.
    preferResolveRef.current = false;
    autoRetriesRef.current = 0;
    resolveSeq.current += 1;
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void loadStream();
    void loadPlaylist();
  }, [loadStream, loadPlaylist]);

  const index = useMemo(() => {
    return playlist.findIndex((p) => p.channel === slug || p.performers[0] === slug);
  }, [playlist, slug]);

  const prevItem = index > 0 ? playlist[index - 1] : null;
  const nextItem = index >= 0 && index < playlist.length - 1 ? playlist[index + 1] : null;

  const handlePrev = useCallback(() => {
    if (prevItem) {
      const newSlug = prevItem.channel ?? prevItem.performers[0] ?? "";
      navigate({
        to: "/live/$site/$slug",
        params: { site, slug: newSlug },
        search: {
          fromSearch: search.fromSearch,
          searchQuery: search.searchQuery,
          roomUrl: prevItem.url,
          streamUrl: prevItem.stream_url ?? "",
          country: search.country,
          category: search.category,
        },
      });
    }
  }, [prevItem, site, search, navigate]);

  const handleNext = useCallback(() => {
    if (nextItem) {
      const newSlug = nextItem.channel ?? nextItem.performers[0] ?? "";
      navigate({
        to: "/live/$site/$slug",
        params: { site, slug: newSlug },
        search: {
          fromSearch: search.fromSearch,
          searchQuery: search.searchQuery,
          roomUrl: nextItem.url,
          streamUrl: nextItem.stream_url ?? "",
          country: search.country,
          category: search.category,
        },
      });
    }
  }, [nextItem, site, search, navigate]);

  // Keyboard navigation
  useEffect(() => {
    function handleKey(e: KeyboardEvent) {
      if (e.key === "ArrowLeft" && prevItem) {
        e.preventDefault();
        handlePrev();
      }
      if (e.key === "ArrowRight" && nextItem) {
        e.preventDefault();
        handleNext();
      }
    }
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [prevItem, nextItem, handlePrev, handleNext]);

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <Button asChild variant="ghost" size="sm">
          <Link to="/live">
            <ArrowLeft className="h-4 w-4 mr-1" />
            Back
          </Link>
        </Button>
        <Radio className="h-5 w-5 text-red-500" />
        <h2 className="text-2xl font-bold">
          {slug}
          <span className="ml-2 text-sm font-normal text-[var(--color-muted-foreground)]">
            {SITE_LABELS[site] ?? site}
          </span>
        </h2>
      </div>

      {streamUrl && (
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="outline" size="sm" onClick={() => copyText(streamUrl, "Stream URL")}>
            <Copy className="mr-1 h-4 w-4" />
            Copy stream URL
          </Button>
          {audioUrl && (
            <Button variant="outline" size="sm" onClick={() => copyText(audioUrl, "Audio URL")}>
              <Copy className="mr-1 h-4 w-4" />
              Copy audio URL
            </Button>
          )}
          <Button
            variant="outline"
            size="sm"
            onClick={() => void openExternal(streamUrl).catch(console.error)}
          >
            <ExternalLink className="mr-1 h-4 w-4" />
            Open stream externally
          </Button>
          <div className="flex flex-wrap items-center gap-1.5">
            <select
              className="h-8 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-xs"
              value={recordSecs}
              onChange={(e) => setRecordSecs(Number(e.target.value))}
              aria-label="Record duration"
              disabled={recording}
            >
              {RECORD_PRESETS.map((p) => (
                <option key={p.secs} value={p.secs}>
                  {p.label}
                </option>
              ))}
            </select>
            <Button
              variant="default"
              size="sm"
              disabled={recording || isRoomOfflineError(streamError)}
              onClick={() => void startRecord()}
            >
              <CircleDot className="mr-1 h-4 w-4 text-red-500" />
              {recording ? "Queuing…" : "Record"}
            </Button>
          </div>
        </div>
      )}

      {!streamUrl && embedUrl && !isRoomOfflineError(streamError) && (
        <div className="space-y-1 text-xs text-[var(--color-muted-foreground)]">
          <p>
            Playing the site embed player (this cam serves separate audio/video streams that
            browsers can&apos;t mux directly). Retry for direct HLS if cookies are configured.
          </p>
          {streamError && <p className="font-mono break-all">Direct HLS failed: {streamError}</p>}
          <ExtLink
            href={getChatUrl(site, slug, search.roomUrl)}
            className="inline-flex items-center gap-1 text-xs underline underline-offset-2"
          >
            <ExternalLink className="h-3 w-3" />
            Open room in browser (full controls + audio)
          </ExtLink>
          <Button
            variant="outline"
            size="sm"
            onClick={() => openInViewer(getChatUrl(site, slug, search.roomUrl))}
          >
            <AppWindow className="mr-1 h-4 w-4" />
            Open in in-app viewer
          </Button>
        </div>
      )}

      {!streamUrl && isRoomOfflineError(streamError) && (
        <div className="rounded-md border border-amber-400/30 bg-amber-400/10 px-3 py-2 text-sm text-amber-300">
          This room looks offline or is in a private show right now — nothing to play.
        </div>
      )}

      {!streamUrl && !embedUrl && !isRoomOfflineError(streamError) && streamError && (
        <div className="space-y-1 text-xs text-[var(--color-muted-foreground)]">
          <p className="font-mono break-all">Direct HLS failed: {streamError}</p>
          <ExtLink
            href={getChatUrl(site, slug, search.roomUrl)}
            className="inline-flex items-center gap-1 text-xs underline underline-offset-2"
          >
            <ExternalLink className="h-3 w-3" />
            Open room in browser
          </ExtLink>
          <Button
            variant="outline"
            size="sm"
            onClick={() => openInViewer(getChatUrl(site, slug, search.roomUrl))}
          >
            <AppWindow className="mr-1 h-4 w-4" />
            Open in in-app viewer
          </Button>
        </div>
      )}

      {error && (
        <div className="flex items-center justify-between rounded-md border border-red-400/30 bg-red-400/10 px-3 py-2 text-sm text-red-400">
          <p>{error}</p>
          <Button variant="ghost" size="sm" onClick={retryStream}>
            Retry
          </Button>
        </div>
      )}

      <div className="flex gap-4 flex-col lg:flex-row">
        {/* Video player */}
        <div className="flex-1">
          <Card className="overflow-hidden">
            <div className="aspect-video bg-black relative">
              {loading ? (
                <div className="flex h-full items-center justify-center text-white/60">
                  Resolving stream...
                </div>
              ) : streamUrl ? (
                <HlsVideoPlayer
                  src={streamUrl}
                  audioSrc={audioUrl || undefined}
                  autoPlay
                  playsInline
                  isLive
                  className="h-full w-full object-contain"
                  onError={handlePlayerError}
                />
              ) : embedUrl && !isRoomOfflineError(streamError) ? (
                <iframe
                  src={embedUrl}
                  className="h-full w-full border-0"
                  style={{ pointerEvents: "auto", touchAction: "manipulation" }}
                  title={`${slug} live stream`}
                  allow="autoplay; encrypted-media; fullscreen; picture-in-picture"
                  allowFullScreen
                />
              ) : (
                <div className="flex h-full items-center justify-center text-white/60">
                  No stream available
                </div>
              )}
            </div>
          </Card>
        </div>

        {/* Chat / Embed panel */}
        <div className="w-full lg:w-96">
          <Card className="h-full">
            <CardHeader className="pb-2">
              <div className="flex items-center justify-between">
                <CardTitle className="text-sm">
                  {site === "chaturbate" ? "Live Chat" : "Chat / Stream"}
                </CardTitle>
                <Button variant="ghost" size="sm" onClick={() => setShowChat(!showChat)}>
                  {showChat ? "Hide" : "Show"}
                </Button>
              </div>
            </CardHeader>
            <CardContent className="p-0">
              {showChat ? (
                // Room pages block framing (X-Frame-Options), so link out
                // instead of embedding a blank frame.
                <div className="space-y-2 p-4">
                  <p className="text-sm text-[var(--color-muted-foreground)]">
                    Chat can&apos;t be embedded here — Chaturbate blocks framing of room pages. Open
                    it in the browser:
                  </p>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() =>
                      void openExternal(getChatUrl(site, slug, search.roomUrl)).catch(console.error)
                    }
                  >
                    <ExternalLink className="mr-1 h-4 w-4" />
                    Open live chat
                  </Button>
                  <p className="break-all font-mono text-xs text-[var(--color-muted-foreground)]">
                    {getChatUrl(site, slug)}
                  </p>
                </div>
              ) : (
                <div className="p-4 text-sm text-[var(--color-muted-foreground)]">
                  Click "Show" to open the chat for{" "}
                  {site === "chaturbate" ? "Chaturbate" : "Stripchat"}.
                </div>
              )}
            </CardContent>
          </Card>
        </div>
      </div>

      {/* Navigation footer */}
      {(prevItem || nextItem) && playlist.length > 1 && (
        <div className="flex items-center justify-between gap-4 border-t border-[var(--color-border)] pt-4">
          <Button
            variant="outline"
            disabled={!prevItem}
            onClick={handlePrev}
            className="min-h-10 gap-1"
            aria-label="Previous stream"
          >
            <ChevronLeft className="h-4 w-4" />
            Previous
          </Button>
          <span className="text-sm text-[var(--color-muted-foreground)]">
            {index + 1} / {playlist.length}
          </span>
          <Button
            variant="outline"
            disabled={!nextItem}
            onClick={handleNext}
            className="min-h-10 gap-1"
            aria-label="Next stream"
          >
            Next
            <ChevronRight className="h-4 w-4" />
          </Button>
        </div>
      )}
    </div>
  );
}
