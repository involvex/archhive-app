import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export const PLAYBACK_SPEEDS = [0.75, 1, 1.25, 1.5, 2] as const;

export type PlaybackSpeed = (typeof PLAYBACK_SPEEDS)[number];

function formatSpeed(rate: number): string {
  return rate === 1 ? "1×" : `${rate}×`;
}

interface PlaybackSpeedControlProps {
  value: number;
  onChange: (rate: PlaybackSpeed) => void;
  className?: string;
}

export function PlaybackSpeedControl({ value, onChange, className }: PlaybackSpeedControlProps) {
  return (
    <div
      role="group"
      aria-label="Playback speed"
      className={cn("flex flex-wrap items-center gap-1", className)}
    >
      <span className="mr-1 text-xs text-[var(--color-muted-foreground)]">Speed</span>
      {PLAYBACK_SPEEDS.map((rate) => {
        const active = value === rate;
        return (
          <Button
            key={rate}
            type="button"
            size="sm"
            variant={active ? "default" : "outline"}
            aria-pressed={active}
            className="min-h-11 min-w-11 px-2"
            onClick={() => onChange(rate)}
          >
            {formatSpeed(rate)}
          </Button>
        );
      })}
    </div>
  );
}
