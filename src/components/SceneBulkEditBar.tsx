import { useState } from "react";
import { toast } from "react-hot-toast";
import { Sparkles } from "lucide-react";
import { api } from "@/lib/api/client";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

interface SceneBulkEditBarProps {
  selectedIds: string[];
  onClear: () => void;
  onApplied: () => void;
  /** Media vault is enabled in settings, so "Move to vault" is offered. */
  canVault?: boolean;
  /** Moves every selected scene into the vault; resolves false on failure. */
  onMoveToVault?: () => Promise<boolean>;
  /** Opens the collection picker for the current selection. */
  onAddToCollection?: () => void;
  /** R25: open Optimize / transcode for the selection. */
  onOptimize?: () => void;
  /** R39: move the current selection to trash. */
  onDelete?: () => void;
}

type EditMode = "add" | "remove";

export function SceneBulkEditBar({
  selectedIds,
  onClear,
  onApplied,
  canVault = false,
  onMoveToVault,
  onAddToCollection,
  onOptimize,
  onDelete,
}: SceneBulkEditBarProps) {
  const [mode, setMode] = useState<EditMode>("add");
  const [performers, setPerformers] = useState("");
  const [tags, setTags] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (selectedIds.length === 0) return null;

  // #26: bulk watched toggle.
  async function handleMarkWatched(watched: boolean) {
    setSaving(true);
    setError(null);
    try {
      await api.markWatched(selectedIds, watched);
      onApplied();
      onClear();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Bulk update failed");
    } finally {
      setSaving(false);
    }
  }

  async function handleApply() {
    const names = performers
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const tagNames = tags
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    if (names.length === 0 && tagNames.length === 0) {
      setError(
        mode === "add" ? "Enter performers or tags to add." : "Enter performers or tags to remove.",
      );
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await api.batchUpdateScenes({
        scene_ids: selectedIds,
        ...(mode === "add"
          ? {
              performers_add: names.length ? names : undefined,
              tags_add: tagNames.length ? tagNames : undefined,
            }
          : {
              performers_remove: names.length ? names : undefined,
              tags_remove: tagNames.length ? tagNames : undefined,
            }),
      });
      setPerformers("");
      setTags("");
      onApplied();
      onClear();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Bulk update failed");
    } finally {
      setSaving(false);
    }
  }

  /**
   * Ask the existing per-scene suggester for every selected scene and apply
   * the union as a single batch update (R03).
   */
  async function handleSuggest() {
    setSaving(true);
    setError(null);
    try {
      const results = await Promise.allSettled(selectedIds.map((id) => api.suggestSceneTags(id)));
      const tags = new Map<string, string>();
      const performers = new Map<string, string>();
      for (const result of results) {
        if (result.status !== "fulfilled") continue;
        for (const tag of result.value.tags ?? []) {
          const key = tag.trim().toLowerCase();
          if (key && !tags.has(key)) tags.set(key, tag.trim());
        }
        for (const performer of result.value.performers ?? []) {
          const key = performer.trim().toLowerCase();
          if (key && !performers.has(key)) performers.set(key, performer.trim());
        }
      }
      const tagNames = [...tags.values()];
      const performerNames = [...performers.values()];
      if (tagNames.length === 0 && performerNames.length === 0) {
        toast("No suggestions found for the selected scenes");
        return;
      }
      await api.batchUpdateScenes({
        scene_ids: selectedIds,
        ...(tagNames.length ? { tags_add: tagNames } : {}),
        ...(performerNames.length ? { performers_add: performerNames } : {}),
      });
      toast.success(
        `Applied ${tagNames.length} tag${tagNames.length === 1 ? "" : "s"} and ${performerNames.length} performer${performerNames.length === 1 ? "" : "s"}`,
      );
      onApplied();
      onClear();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Suggest tags failed");
    } finally {
      setSaving(false);
    }
  }

  async function handleVault() {
    if (!onMoveToVault) return;
    setSaving(true);
    setError(null);
    try {
      // The caller owns the biometric prompt, the per-scene failures and the
      // toast; it returns false when nothing was moved so we keep the bar open.
      const moved = await onMoveToVault();
      if (moved) {
        onApplied();
        onClear();
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : "Move to vault failed");
    } finally {
      setSaving(false);
    }
  }

  const verb = mode === "add" ? "Add" : "Remove";

  return (
    <div className="sticky top-0 z-10 rounded-lg border border-[var(--color-border)] bg-[var(--color-card)] p-3 shadow-md">
      <div className="mb-2 flex items-center justify-between gap-2">
        <p className="text-sm font-medium">{selectedIds.length} scene(s) selected</p>
        <Button variant="ghost" size="sm" onClick={onClear}>
          Clear
        </Button>
      </div>
      <div className="mb-2 flex gap-2">
        <Button
          variant={mode === "add" ? "default" : "outline"}
          size="sm"
          onClick={() => setMode("add")}
        >
          Add
        </Button>
        <Button
          variant={mode === "remove" ? "default" : "outline"}
          size="sm"
          onClick={() => setMode("remove")}
        >
          Remove
        </Button>
      </div>
      <div className="grid gap-2 md:grid-cols-2">
        <Input
          placeholder={`${verb} performers (comma-separated)`}
          value={performers}
          onChange={(e) => setPerformers(e.target.value)}
        />
        <Input
          placeholder={`${verb} tags (comma-separated)`}
          value={tags}
          onChange={(e) => setTags(e.target.value)}
        />
      </div>
      {error && <p className="mt-2 text-sm text-red-500">{error}</p>}
      <div className="mt-2 flex flex-wrap justify-end gap-2">
        <Button variant="outline" onClick={() => void handleSuggest()} disabled={saving}>
          <Sparkles className="mr-1.5 h-4 w-4" />
          Suggest tags
        </Button>
        <Button variant="outline" onClick={() => void handleMarkWatched(true)} disabled={saving}>
          Mark watched
        </Button>
        <Button variant="outline" onClick={() => void handleMarkWatched(false)} disabled={saving}>
          Clear watched
        </Button>
        {onAddToCollection && (
          <Button variant="outline" onClick={onAddToCollection} disabled={saving}>
            Add to collection
          </Button>
        )}
        {canVault && onMoveToVault && (
          <Button variant="outline" onClick={() => void handleVault()} disabled={saving}>
            Move to vault
          </Button>
        )}
        {onOptimize && (
          <Button variant="outline" onClick={onOptimize} disabled={saving}>
            Optimize…
          </Button>
        )}
        {onDelete && (
          <Button variant="outline" onClick={onDelete} disabled={saving}>
            Move selected to trash
          </Button>
        )}
        <Button onClick={() => void handleApply()} disabled={saving}>
          {saving ? "Applying…" : "Apply to selected"}
        </Button>
      </div>
    </div>
  );
}
