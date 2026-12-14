import { HatGlasses, X } from "lucide-react";
import { useIncognitoStore } from "@/lib/stores/incognito";
import { Button } from "@/components/ui/button";

/**
 * R45: visible strip while an incognito session is on. Exit clears the
 * in-memory flag only — existing history is left alone.
 */
export function IncognitoBanner() {
  const enabled = useIncognitoStore((s) => s.enabled);
  const setEnabled = useIncognitoStore((s) => s.setEnabled);

  if (!enabled) return null;

  return (
    <div
      role="status"
      className="mb-3 flex items-center gap-2 rounded-md border border-violet-500/30 bg-violet-500/10 px-3 py-2 text-sm text-violet-200"
    >
      <HatGlasses className="h-4 w-4 shrink-0" aria-hidden />
      <span className="min-w-0 flex-1">
        Incognito session — watch progress and recent searches won&apos;t be saved. Downloads and
        saved searches still work.
      </span>
      <Button
        type="button"
        size="sm"
        variant="outline"
        className="h-8 shrink-0 border-violet-400/40 bg-transparent text-violet-100 hover:bg-violet-500/20"
        onClick={() => setEnabled(false)}
      >
        <X className="h-3.5 w-3.5 mr-1" aria-hidden />
        Exit
      </Button>
    </div>
  );
}
