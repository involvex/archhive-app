import { useEffect, useState } from "react";
import { toast } from "react-hot-toast";
import { api } from "@/lib/api/client";
import type { TranscodePreset } from "@/lib/types";
import { Button } from "@/components/ui/button";

interface OptimizeScenesDialogProps {
  sceneIds: string[];
  open: boolean;
  onClose: () => void;
  onDone: () => void;
}

export function OptimizeScenesDialog({
  sceneIds,
  open,
  onClose,
  onDone,
}: OptimizeScenesDialogProps) {
  const [preset, setPreset] = useState<TranscodePreset>("720");
  const [keepOriginal, setKeepOriginal] = useState(false);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("");

  // Reset form when the dialog opens (not while a run is in progress).
  useEffect(() => {
    if (!open || busy) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- intentional open-reset
    setStatus("");
    setPreset("720");
    setKeepOriginal(false);
  }, [open, busy]);

  if (!open || sceneIds.length === 0) return null;

  async function run() {
    if (busy) return;
    setBusy(true);
    setStatus("Starting…");
    let unlisten = () => {};
    try {
      unlisten = await api.subscribeTranscodeProgress((p) => {
        const pct = p.fraction != null ? ` ${Math.round(p.fraction * 100)}%` : "";
        setStatus(
          `${p.phase}${pct} (${p.index + 1}/${p.total})${p.message ? `: ${p.message}` : ""}`,
        );
      });
      const result = await api.transcodeScenes({
        scene_ids: sceneIds,
        preset,
        keep_original: keepOriginal,
      });
      if (result.failed === 0) {
        toast.success(`Optimized ${result.succeeded} scene${result.succeeded === 1 ? "" : "s"}`);
      } else {
        toast.error(
          `Optimized ${result.succeeded}, failed ${result.failed}${
            result.errors[0] ? `: ${result.errors[0]}` : ""
          }`,
        );
      }
      onDone();
      onClose();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : "Optimize failed");
      setStatus(e instanceof Error ? e.message : "Optimize failed");
    } finally {
      unlisten();
      setBusy(false);
    }
  }

  return (
    <div className="fixed inset-0 z-[120] flex items-center justify-center bg-black/60 p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="optimize-title"
        className="w-full max-w-md rounded-lg border border-[var(--color-border)] bg-[var(--color-card)] p-4 shadow-xl"
      >
        <h3 id="optimize-title" className="text-lg font-semibold">
          Optimize {sceneIds.length === 1 ? "scene" : `${sceneIds.length} scenes`}
        </h3>
        <p className="mt-2 text-sm text-[var(--color-muted-foreground)]">
          Re-encode to H.264 + AAC MP4 for smaller files and broader playback. This can take a while
          on large videos.
        </p>

        <fieldset className="mt-4 space-y-2" disabled={busy}>
          <legend className="text-sm font-medium">Preset</legend>
          <label className="flex items-center gap-2 text-sm">
            <input
              type="radio"
              name="optimize-preset"
              checked={preset === "720"}
              onChange={() => setPreset("720")}
            />
            720p (default)
          </label>
          <label className="flex items-center gap-2 text-sm">
            <input
              type="radio"
              name="optimize-preset"
              checked={preset === "480"}
              onChange={() => setPreset("480")}
            />
            480p
          </label>
          <label className="mt-3 flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={keepOriginal}
              onChange={(e) => setKeepOriginal(e.target.checked)}
            />
            Keep original as {"{stem}.orig.{ext}"}
          </label>
        </fieldset>

        {status && (
          <p className="mt-3 text-xs text-[var(--color-muted-foreground)]" aria-live="polite">
            {status}
          </p>
        )}

        <div className="mt-4 flex justify-end gap-2">
          <Button variant="outline" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button onClick={() => void run()} disabled={busy}>
            {busy ? "Optimizing…" : "Optimize"}
          </Button>
        </div>
      </div>
    </div>
  );
}
