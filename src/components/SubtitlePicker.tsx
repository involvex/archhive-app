import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import type { SubtitleTrack } from "@/lib/types";

interface SubtitlePickerProps {
  tracks: SubtitleTrack[];
  value: string;
  onChange: (trackId: string) => void;
  className?: string;
}

export function SubtitlePicker({ tracks, value, onChange, className }: SubtitlePickerProps) {
  if (tracks.length === 0) return null;
  return (
    <div
      role="group"
      aria-label="Subtitles"
      className={cn("flex flex-wrap items-center gap-1", className)}
    >
      <span className="mr-1 text-xs text-[var(--color-muted-foreground)]">Subtitles</span>
      <Button
        type="button"
        size="sm"
        variant={value === "" ? "default" : "outline"}
        aria-pressed={value === ""}
        className="min-h-11 px-2"
        onClick={() => onChange("")}
      >
        Off
      </Button>
      {tracks.map((track) => {
        const active = value === track.id;
        return (
          <Button
            key={track.id}
            type="button"
            size="sm"
            variant={active ? "default" : "outline"}
            aria-pressed={active}
            className="min-h-11 px-2"
            onClick={() => onChange(track.id)}
          >
            {track.label}
          </Button>
        );
      })}
    </div>
  );
}
