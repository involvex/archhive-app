import { Link } from "@tanstack/react-router";
import { RefreshCw, Wifi, WifiOff } from "lucide-react";
import { useLanConnection } from "@/hooks/useLanConnection";
import { useOfflineOutboxCount } from "@/hooks/useOfflineOutbox";
import { Button } from "@/components/ui/button";

interface ConnectionStatusChipProps {
  showRefresh?: boolean;
  className?: string;
}

export function ConnectionStatusChip({
  showRefresh = true,
  className = "",
}: ConnectionStatusChipProps) {
  const { state, message, refresh } = useLanConnection();
  const offlineCount = useOfflineOutboxCount();

  const connected = state === "connected";
  const checking = state === "checking";
  const Icon = connected ? Wifi : WifiOff;
  const color = connected
    ? "border-green-600/40 bg-green-950/30 text-green-200"
    : checking
      ? "border-yellow-600/40 bg-yellow-950/30 text-yellow-200"
      : "border-red-600/40 bg-red-950/30 text-red-200";

  return (
    <div
      className={`flex flex-wrap items-center gap-2 rounded-md border px-3 py-2 text-sm ${color} ${className}`}
    >
      <Icon className="h-4 w-4 shrink-0" />
      <span className="min-w-0 flex-1">{message}</span>
      {offlineCount > 0 && (
        <Link
          to="/downloads"
          className="shrink-0 rounded-full border border-amber-500/40 bg-amber-950/40 px-2 py-0.5 text-xs font-medium text-amber-100 hover:bg-amber-900/50"
          title="URLs waiting to send when LAN reconnects"
        >
          Queued offline ({offlineCount})
        </Link>
      )}
      {!connected && state === "error" && (
        <Button asChild variant="outline" size="sm" className="h-7 text-xs">
          <Link to="/settings">Settings</Link>
        </Button>
      )}
      {showRefresh && (
        <Button
          variant="ghost"
          size="sm"
          className="h-7 px-2"
          onClick={() => void refresh()}
          disabled={checking}
          aria-label="Refresh connection"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${checking ? "animate-spin" : ""}`} />
        </Button>
      )}
    </div>
  );
}
