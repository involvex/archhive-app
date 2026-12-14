import { Cookie, WifiOff, ShieldAlert, AlertCircle } from "lucide-react";
import { cn } from "@/lib/utils";
import { siteErrorClassLabel, type SiteErrorClass } from "@/lib/sites/status";

export function SiteStatusBadges({
  hasCookies,
  requiresCookies,
  lastError,
  compact = false,
  className,
}: {
  /** True when the vault has a cookie jar for this site (presence only). */
  hasCookies: boolean;
  requiresCookies?: boolean;
  lastError?: SiteErrorClass | null;
  compact?: boolean;
  className?: string;
}) {
  const cookieLabel = hasCookies
    ? "Cookies present"
    : requiresCookies
      ? "Cookies missing"
      : "No cookies";
  const ErrorIcon =
    lastError === "auth" ? ShieldAlert : lastError === "network" ? WifiOff : AlertCircle;

  return (
    <span className={cn("flex flex-wrap items-center gap-1", className)}>
      <span
        className={cn(
          "inline-flex items-center gap-0.5 rounded-full px-1.5 py-0.5 text-[10px] font-medium",
          hasCookies
            ? "bg-emerald-950/50 text-emerald-300"
            : requiresCookies
              ? "bg-amber-950/50 text-amber-200"
              : "bg-[var(--color-secondary)] text-[var(--color-muted-foreground)]",
        )}
        title={cookieLabel}
      >
        <Cookie className="h-3 w-3" aria-hidden />
        {!compact && (
          <span>{hasCookies ? "Cookies" : requiresCookies ? "Need cookies" : "No cookies"}</span>
        )}
        {compact && <span className="sr-only">{cookieLabel}</span>}
      </span>
      {lastError && (
        <span
          className={cn(
            "inline-flex items-center gap-0.5 rounded-full px-1.5 py-0.5 text-[10px] font-medium",
            lastError === "auth"
              ? "bg-rose-950/50 text-rose-300"
              : lastError === "network"
                ? "bg-sky-950/50 text-sky-300"
                : "bg-[var(--color-secondary)] text-[var(--color-muted-foreground)]",
          )}
          title={`Last error: ${siteErrorClassLabel(lastError)}`}
        >
          <ErrorIcon className="h-3 w-3" aria-hidden />
          <span>{siteErrorClassLabel(lastError)}</span>
        </span>
      )}
    </span>
  );
}
