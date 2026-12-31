import { useEffect, useRef, useState } from "react";
import { Link } from "@tanstack/react-router";
import { api } from "@/lib/api/client";
import {
  sceneThumbUrl,
  sceneMediaUrl,
  isWebPlayableScene,
  isHttpMediaSrc,
  isVideoScene,
} from "@/lib/mediaUrl";
import { getAppRuntime } from "@/lib/runtime";
import { HlsVideoPlayer } from "@/components/HlsVideoPlayer";
import { ExtLink } from "@/components/ExtLink";
import { EnrichDialog } from "@/components/EnrichDialog";
import { ReadonlyComments } from "@/components/ReadonlyComments";
import { useSettingsStore } from "@/lib/stores/settings";
import { OptimizeScenesDialog } from "@/components/OptimizeScenesDialog";
import type { Scene } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Check, Copy, Database, ImagePlus, Link2, Star, Upload, X } from "lucide-react";

function studioSlug(name: string): string {
  const slug = name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return slug || `studio-${name.length}`;
}

interface SceneDetailsDialogProps {
  scene: Scene | null;
  open: boolean;
  onClose: () => void;
}

function formatBytes(bytes?: number): string | null {
  if (bytes == null) return null;
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function SceneDetailsBody({ scene, onClose }: { scene: Scene; onClose: () => void }) {
  const [detail, setDetail] = useState<Scene | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [probing, setProbing] = useState(false);
  const [probeResult, setProbeResult] = useState("");
  const [copied, setCopied] = useState(false);
  const [enrichOpen, setEnrichOpen] = useState(false);
  const [thumbUrl, setThumbUrl] = useState("");
  const [thumbBusy, setThumbBusy] = useState(false);
  const [thumbMsg, setThumbMsg] = useState<string | null>(null);
  const [optimizeOpen, setOptimizeOpen] = useState(false);
  const thumbFileRef = useRef<HTMLInputElement>(null);
  const showComments = useSettingsStore((s) => s.settings.show_readonly_comments === true);

  useEffect(() => {
    let cancelled = false;
    void api
      .getScene(scene.id)
      .then((data) => {
        if (!cancelled) setDetail(data);
      })
      .catch((e) => {
        if (!cancelled) setError(e instanceof Error ? e.message : "Failed to load details");
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [scene.id]);

  const data = detail ?? scene;
  const thumbSrc = sceneThumbUrl(data);
  const mediaSrc = sceneMediaUrl(data);
  const showVideo = isWebPlayableScene(data) && mediaSrc;
  const useCors = isHttpMediaSrc(mediaSrc) && getAppRuntime() === "desktop-tauri";
  const fileSize = formatBytes(data.file_size);

  async function probeMetadata() {
    if (probing) return;
    setProbing(true);
    setProbeResult("");
    try {
      const updated = await api.probeSceneMetadata(scene.id);
      setDetail(updated);
      setProbeResult("Done");
    } catch (e) {
      setProbeResult(e instanceof Error ? e.message : "Probe failed");
    } finally {
      setProbing(false);
    }
  }

  async function applyThumbFromUrl() {
    const url = thumbUrl.trim();
    if (!url || thumbBusy || !data.path) return;
    setThumbBusy(true);
    setThumbMsg(null);
    try {
      const updated = await api.setSceneThumbFromUrl(scene.id, url);
      setDetail(updated);
      setThumbMsg("Thumbnail updated from URL");
      setThumbUrl("");
    } catch (e) {
      setThumbMsg(e instanceof Error ? e.message : "Failed to set thumbnail from URL");
    } finally {
      setThumbBusy(false);
    }
  }

  async function applyThumbFromFile(file: File) {
    if (thumbBusy || !data.path) return;
    setThumbBusy(true);
    setThumbMsg(null);
    try {
      const dataUrl = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result ?? ""));
        reader.onerror = () => reject(new Error("Could not read image file"));
        reader.readAsDataURL(file);
      });
      const updated = await api.setSceneThumbFromImage(scene.id, dataUrl);
      setDetail(updated);
      setThumbMsg("Thumbnail uploaded");
    } catch (e) {
      setThumbMsg(e instanceof Error ? e.message : "Failed to upload thumbnail");
    } finally {
      setThumbBusy(false);
    }
  }

  // Q12: copy a compact debug payload for bug reports.
  async function copyDebugJson() {
    const payload = {
      id: data.id,
      title: data.title,
      path: data.path,
      thumb: data.thumb,
      source_url: data.source_url,
      duration: data.duration,
      width: data.width,
      height: data.height,
      file_size: data.file_size,
      channel: data.channel,
      studio_name: data.studio_name,
      date: data.date,
      rating: data.rating,
      performers: data.performers,
      tags: data.tags,
      phash: data.phash,
      oshash: data.oshash,
    };
    try {
      await navigator.clipboard.writeText(JSON.stringify(payload, null, 2));
    } catch {
      const ta = document.createElement("textarea");
      ta.value = JSON.stringify(payload, null, 2);
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      ta.remove();
    }
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  return (
    <>
      <div className="mb-4 flex items-center justify-between gap-2">
        <h3 className="text-lg font-semibold line-clamp-2">{data.title}</h3>
        <button
          type="button"
          onClick={onClose}
          className="shrink-0 rounded p-1 hover:bg-[var(--color-muted)]"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      {showVideo ? (
        <div className="mb-4 aspect-video overflow-hidden rounded-md bg-black">
          <HlsVideoPlayer
            src={mediaSrc}
            controls
            playsInline
            crossOrigin={useCors ? "anonymous" : undefined}
            className="h-full w-full"
          />
        </div>
      ) : (
        thumbSrc && (
          <div className="mb-4 aspect-video overflow-hidden rounded-md bg-[var(--color-muted)]">
            <img src={thumbSrc} alt={data.title} className="h-full w-full object-cover" />
          </div>
        )
      )}

      {loading && <p className="text-sm text-[var(--color-muted-foreground)]">Loading details…</p>}
      {error && <p className="text-sm text-red-500">{error}</p>}

      {data.path && (
        <div className="mb-4 space-y-2 rounded-md border border-[var(--color-border)] p-3">
          <p className="flex items-center gap-1.5 text-sm font-medium">
            <ImagePlus className="h-3.5 w-3.5" />
            Custom thumbnail
          </p>
          <div className="flex flex-wrap gap-2">
            <Input
              value={thumbUrl}
              onChange={(e) => setThumbUrl(e.target.value)}
              placeholder="https://… image URL"
              className="min-w-[12rem] flex-1 text-xs"
              aria-label="Thumbnail image URL"
              disabled={thumbBusy}
            />
            <Button
              variant="outline"
              size="sm"
              disabled={thumbBusy || !thumbUrl.trim()}
              onClick={() => void applyThumbFromUrl()}
            >
              <Link2 className="h-3.5 w-3.5" />
              Set from URL
            </Button>
            <input
              ref={thumbFileRef}
              type="file"
              accept="image/jpeg,image/png,image/webp,image/gif"
              className="hidden"
              onChange={(e) => {
                const file = e.target.files?.[0];
                e.target.value = "";
                if (file) void applyThumbFromFile(file);
              }}
            />
            <Button
              variant="outline"
              size="sm"
              disabled={thumbBusy}
              onClick={() => thumbFileRef.current?.click()}
            >
              <Upload className="h-3.5 w-3.5" />
              Upload image
            </Button>
          </div>
          {thumbMsg && (
            <p
              className={`text-xs ${
                thumbMsg.toLowerCase().includes("fail") ||
                thumbMsg.toLowerCase().includes("invalid")
                  ? "text-red-500"
                  : "text-[var(--color-muted-foreground)]"
              }`}
            >
              {thumbMsg}
            </p>
          )}
        </div>
      )}

      <dl className="space-y-2 text-sm">
        {data.path && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Path</dt>
            <dd className="break-all font-mono text-xs">{data.path}</dd>
          </div>
        )}
        {data.source_url && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Source URL</dt>
            <dd className="break-all">
              <ExtLink href={data.source_url}>{data.source_url}</ExtLink>
            </dd>
          </div>
        )}
        {fileSize && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">File size</dt>
            <dd>{fileSize}</dd>
          </div>
        )}
        {data.width != null && data.height != null && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Resolution</dt>
            <dd>
              {data.width}×{data.height}
            </dd>
          </div>
        )}
        {data.rating != null && data.rating > 0 && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Rating</dt>
            <dd className="flex items-center gap-0.5">
              {[1, 2, 3, 4, 5].map((i) => (
                <Star
                  key={i}
                  className={
                    "h-4 w-4 " +
                    (i <= data.rating! ? "fill-yellow-400 text-yellow-400" : "text-gray-400/50")
                  }
                />
              ))}
            </dd>
          </div>
        )}
        {data.phash && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">pHash</dt>
            <dd className="break-all font-mono text-xs">{data.phash}</dd>
          </div>
        )}
        {data.oshash && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">oShash</dt>
            <dd className="break-all font-mono text-xs">{data.oshash}</dd>
          </div>
        )}
        {(data.studio_name || data.channel) && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Studio</dt>
            <dd>
              <Link
                to="/library/studios/$studioId"
                params={{
                  studioId: studioSlug((data.studio_name || data.channel || "").trim()),
                }}
                className="text-[var(--color-primary)] hover:underline"
                onClick={onClose}
              >
                {data.studio_name || data.channel}
              </Link>
            </dd>
          </div>
        )}
        {data.date && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Date</dt>
            <dd>{data.date}</dd>
          </div>
        )}
        {data.stash_id && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">StashDB</dt>
            <dd className="text-xs text-[var(--color-muted-foreground)]">
              Linked
              {data.stashdb_updated_at ? ` · enriched ${data.stashdb_updated_at.slice(0, 10)}` : ""}
            </dd>
          </div>
        )}
        {data.performers.length > 0 && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Performers</dt>
            <dd>{data.performers.join(", ")}</dd>
          </div>
        )}
        {data.tags.length > 0 && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Tags</dt>
            <dd className="flex flex-wrap gap-1">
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
        {data.notes && (
          <div>
            <dt className="text-[var(--color-muted-foreground)]">Notes</dt>
            <dd className="whitespace-pre-wrap text-xs">{data.notes}</dd>
          </div>
        )}
      </dl>

      <ReadonlyComments url={data.source_url} enabled={showComments} />

      <div className="mt-4 flex flex-wrap items-center gap-2 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
        {probeResult && (
          <span className="text-xs text-[var(--color-muted-foreground)]">{probeResult}</span>
        )}
        <div className="flex-1" />
        <Button variant="outline" size="sm" onClick={() => void copyDebugJson()}>
          {copied ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
          {copied ? "Copied" : "Copy debug JSON"}
        </Button>
        <Button variant="outline" size="sm" onClick={() => void probeMetadata()} disabled={probing}>
          {probing ? "Probing…" : "Probe metadata"}
        </Button>
        {data.path && isVideoScene(data) && (
          <Button
            variant="outline"
            size="sm"
            onClick={() => setOptimizeOpen(true)}
            disabled={probing}
          >
            Optimize…
          </Button>
        )}
        <Button variant="outline" size="sm" onClick={() => setEnrichOpen(true)}>
          <Database className="h-3.5 w-3.5" />
          Enrich from StashDB
        </Button>
        <Button variant="outline" onClick={onClose}>
          Close
        </Button>
      </div>
      <EnrichDialog
        scene={data}
        open={enrichOpen}
        onClose={() => setEnrichOpen(false)}
        onApplied={(updated) => setDetail(updated)}
      />
      <OptimizeScenesDialog
        sceneIds={[scene.id]}
        open={optimizeOpen}
        onClose={() => setOptimizeOpen(false)}
        onDone={() => {
          void api
            .getScene(scene.id)
            .then(setDetail)
            .catch(() => undefined);
        }}
      />
    </>
  );
}

export function SceneDetailsDialog({ scene, open, onClose }: SceneDetailsDialogProps) {
  if (!open || !scene) return null;

  return (
    <div className="fixed inset-0 z-[100] flex items-center justify-center bg-black/60 p-4">
      <div
        role="dialog"
        aria-modal="true"
        className="max-h-[92dvh] w-full max-w-lg overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-card)] p-4 shadow-xl"
      >
        <SceneDetailsBody key={scene.id} scene={scene} onClose={onClose} />
      </div>
    </div>
  );
}
