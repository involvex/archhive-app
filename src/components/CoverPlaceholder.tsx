import { Film } from "lucide-react";
import { cn } from "@/lib/utils";

/** Empty / broken cover tile — film icon instead of a blank box (R43). */
export function CoverPlaceholder({
  className,
  iconClassName,
}: {
  className?: string;
  iconClassName?: string;
}) {
  return (
    <div
      role="img"
      aria-label="No preview"
      className={cn(
        "flex h-full items-center justify-center text-[var(--color-muted-foreground)]",
        className,
      )}
    >
      <Film className={cn("h-8 w-8", iconClassName)} aria-hidden />
    </div>
  );
}
