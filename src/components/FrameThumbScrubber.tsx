import { Camera, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { formatDuration } from "@/components/SceneCard";
import { clampFrameSeek } from "@/lib/frameThumbScrubber";

interface FrameThumbScrubberProps {
  durationSecs: number;
  valueSecs: number;
  confirming?: boolean;
  onChange: (seconds: number) => void;
  onConfirm: () => void;
  onCancel: () => void;
}

/**
 * Dedicated player scrubber for picking an arbitrary frame as the scene
 * thumbnail (R13 / #16 remaining / #31 select-frame slice).
 */
export function FrameThumbScrubber({
  durationSecs,
  valueSecs,
  confirming = false,
  onChange,
  onConfirm,
  onCancel,
}: FrameThumbScrubberProps) {
  const max = durationSecs > 0 ? durationSecs : 0;
  const value = clampFrameSeek(valueSecs, max || Number.POSITIVE_INFINITY);

  return (
    <div
      className="space-y-3 rounded-md border border-[var(--color-border)] bg-[var(--color-muted)]/40 px-3 py-3"
      role="group"
      aria-label="Select thumbnail frame"
    >
      <div className="flex items-center justify-between gap-2">
        <p className="text-sm font-medium">Select thumbnail frame</p>
        <span className="font-mono text-xs text-[var(--color-muted-foreground)]">
          {formatDuration(Math.floor(value))}
          {max > 0 ? ` / ${formatDuration(Math.floor(max))}` : ""}
        </span>
      </div>
      <input
        type="range"
        min={0}
        max={max > 0 ? max : 1}
        step={0.1}
        value={max > 0 ? value : 0}
        disabled={max <= 0 || confirming}
        onChange={(e) => onChange(clampFrameSeek(Number(e.target.value), max))}
        className="h-11 w-full cursor-pointer accent-[var(--color-primary)] disabled:cursor-not-allowed disabled:opacity-50"
        aria-label="Thumbnail frame position"
        aria-valuemin={0}
        aria-valuemax={max}
        aria-valuenow={value}
      />
      {max <= 0 && (
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Duration unknown — wait for the video to load, then scrub again.
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="min-h-11"
          onClick={onCancel}
          disabled={confirming}
        >
          <X className="h-3.5 w-3.5" />
          Cancel
        </Button>
        <Button
          type="button"
          size="sm"
          className="min-h-11"
          onClick={onConfirm}
          disabled={confirming || max <= 0}
          title="Write the scene thumbnail from this frame"
        >
          <Camera className="h-3.5 w-3.5" />
          {confirming ? "Saving…" : "Use this frame"}
        </Button>
      </div>
    </div>
  );
}
