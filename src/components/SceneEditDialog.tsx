import { useEffect, useState } from "react";
import { api } from "@/lib/api/client";
import type { ContentRating, Scene } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Star, X } from "lucide-react";

interface SceneEditDialogProps {
  scene: Scene | null;
  open: boolean;
  onClose: () => void;
  onSaved: (scene: Scene) => void;
  onDeleted?: (id: string) => void;
}

function SceneEditForm({
  scene,
  onClose,
  onSaved,
  onDeleted,
}: {
  scene: Scene;
  onClose: () => void;
  onSaved: (scene: Scene) => void;
  onDeleted?: (id: string) => void;
}) {
  const [title, setTitle] = useState(scene.title);
  const [performers, setPerformers] = useState(scene.performers.join(", "));
  const [tags, setTags] = useState(scene.tags.join(", "));
  const [studioName, setStudioName] = useState((scene.studio_name ?? scene.channel ?? "").trim());
  const [studioOptions, setStudioOptions] = useState<string[]>([]);
  const [renameFile, setRenameFile] = useState(false);
  const [notes, setNotes] = useState(scene.notes ?? "");
  const [rating, setRating] = useState(scene.rating ?? 0);
  const [contentRating, setContentRating] = useState<ContentRating>(scene.content_rating ?? "nsfw");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [suggestedTags, setSuggestedTags] = useState<string[]>([]);
  const [suggestedPerformers, setSuggestedPerformers] = useState<string[]>([]);

  useEffect(() => {
    let cancelled = false;
    api
      .suggestSceneTags(scene.id)
      .then((s) => {
        if (cancelled) return;
        setSuggestedTags(s.tags ?? []);
        setSuggestedPerformers(s.performers ?? []);
      })
      .catch(() => {
        if (!cancelled) {
          setSuggestedTags([]);
          setSuggestedPerformers([]);
        }
      });
    api
      .listStudios()
      .then((rows) => {
        if (!cancelled) setStudioOptions(rows.map((r) => r.name).filter(Boolean));
      })
      .catch(() => {
        if (!cancelled) setStudioOptions([]);
      });
    return () => {
      cancelled = true;
    };
  }, [scene.id]);

  function applySuggestedTag(tag: string) {
    const current = tags
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    if (current.some((t) => t.toLowerCase() === tag.toLowerCase())) return;
    setTags([...current, tag].join(", "));
    setSuggestedTags((prev) => prev.filter((t) => t.toLowerCase() !== tag.toLowerCase()));
  }

  function applySuggestedPerformer(name: string) {
    const current = performers
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    if (current.some((t) => t.toLowerCase() === name.toLowerCase())) return;
    setPerformers([...current, name].join(", "));
    setSuggestedPerformers((prev) => prev.filter((t) => t.toLowerCase() !== name.toLowerCase()));
  }

  async function handleSave() {
    setSaving(true);
    setError(null);
    try {
      const performerList = performers
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
      const tagList = tags
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
      const updated = await api.updateScene(scene.id, {
        title: title.trim() || scene.title,
        performers: performerList,
        tags: tagList,
        rename_file: renameFile,
        notes: notes.trim() || undefined,
        rating,
        content_rating: contentRating,
        studio_name: studioName.trim(),
      });
      onSaved(updated);
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Save failed");
    } finally {
      setSaving(false);
    }
  }

  async function handleDelete(deleteFiles: boolean) {
    setDeleting(true);
    setError(null);
    try {
      await api.deleteScene(scene.id, deleteFiles);
      onDeleted?.(scene.id);
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Delete failed");
    } finally {
      setDeleting(false);
    }
  }

  return (
    <>
      <div className="mb-4 flex items-center justify-between">
        <h3 className="text-lg font-semibold">Edit scene</h3>
        <button
          type="button"
          onClick={onClose}
          className="rounded p-1 hover:bg-[var(--color-muted)]"
        >
          <X className="h-4 w-4" />
        </button>
      </div>
      <div className="space-y-3">
        <div>
          <label className="mb-1 block text-xs text-[var(--color-muted-foreground)]">Title</label>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </div>
        <div>
          <label className="mb-1 block text-xs text-[var(--color-muted-foreground)]">
            Performers (comma-separated)
          </label>
          <Input value={performers} onChange={(e) => setPerformers(e.target.value)} />
        </div>
        <div>
          <label className="mb-1 block text-xs text-[var(--color-muted-foreground)]">
            Tags (comma-separated)
          </label>
          <Input value={tags} onChange={(e) => setTags(e.target.value)} />
          {(suggestedTags.length > 0 || suggestedPerformers.length > 0) && (
            <div className="mt-2 space-y-1">
              <p className="text-[10px] text-[var(--color-muted-foreground)]">
                Suggested (tap to add)
              </p>
              <div className="flex flex-wrap gap-1">
                {suggestedPerformers.map((p) => (
                  <button
                    key={`p-${p}`}
                    type="button"
                    onClick={() => applySuggestedPerformer(p)}
                    className="rounded-full border border-[var(--color-border)] px-2 py-0.5 text-xs hover:bg-[var(--color-muted)]"
                  >
                    + {p}
                  </button>
                ))}
                {suggestedTags.map((t) => (
                  <button
                    key={`t-${t}`}
                    type="button"
                    onClick={() => applySuggestedTag(t)}
                    className="rounded-full border border-[var(--color-border)] px-2 py-0.5 text-xs hover:bg-[var(--color-muted)]"
                  >
                    #{t}
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
        <div>
          <label className="mb-1 block text-xs text-[var(--color-muted-foreground)]">Studio</label>
          <Input
            value={studioName}
            onChange={(e) => setStudioName(e.target.value)}
            list="scene-edit-studio-options"
            placeholder="Studio or channel brand"
          />
          <datalist id="scene-edit-studio-options">
            {studioOptions.map((name) => (
              <option key={name} value={name} />
            ))}
          </datalist>
        </div>
        <div>
          <label className="mb-1 block text-xs text-[var(--color-muted-foreground)]">
            Content rating
          </label>
          <select
            className="w-full rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 py-1.5 text-sm"
            value={contentRating}
            onChange={(e) => setContentRating(e.target.value as ContentRating)}
          >
            <option value="sfw">SFW</option>
            <option value="nsfw">NSFW</option>
            <option value="explicit">Explicit</option>
          </select>
        </div>
        <div>
          <label className="mb-1 block text-xs text-[var(--color-muted-foreground)]">Notes</label>
          <textarea
            value={notes}
            onChange={(e) => setNotes(e.target.value)}
            rows={4}
            className="w-full rounded-md border border-[var(--color-border)] bg-[var(--color-input)] p-2 text-sm"
            placeholder="Personal notes, timestamps, ratings..."
          />
        </div>
        <div>
          <label className="mb-1 block text-xs text-[var(--color-muted-foreground)]">Rating</label>
          <div className="flex gap-1">
            {[1, 2, 3, 4, 5].map((i) => (
              <button
                key={i}
                type="button"
                onClick={() => setRating(i === rating ? 0 : i)}
                className="cursor-pointer rounded p-0.5 hover:bg-[var(--color-muted)]"
                aria-label={`Set rating to ${i} star${i === 1 ? "" : "s"}`}
              >
                <Star
                  className={
                    "h-5 w-5 " +
                    (i <= rating ? "fill-yellow-400 text-yellow-400" : "text-gray-400/50")
                  }
                />
              </button>
            ))}
          </div>
        </div>
        {scene.path && (
          <label className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={renameFile}
              onChange={(e) => setRenameFile(e.target.checked)}
            />
            Rename file on disk to match title
          </label>
        )}
        {error && <p className="text-sm text-red-500">{error}</p>}
      </div>

      {confirmDelete ? (
        <div className="mt-4 space-y-2 rounded-md border border-red-400/30 bg-red-400/10 p-3">
          <p className="text-sm">Delete this scene?</p>
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="outline"
              onClick={() => setConfirmDelete(false)}
              disabled={deleting}
            >
              Cancel
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => void handleDelete(false)}
              disabled={deleting}
            >
              Remove from library
            </Button>
            <Button
              size="sm"
              variant="destructive"
              onClick={() => void handleDelete(true)}
              disabled={deleting}
            >
              Also delete file
            </Button>
          </div>
        </div>
      ) : (
        <div className="mt-4 flex justify-between gap-2 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
          <Button
            variant="outline"
            className="text-red-400"
            onClick={() => setConfirmDelete(true)}
            disabled={saving}
          >
            Delete…
          </Button>
          <div className="flex gap-2">
            <Button variant="outline" onClick={onClose} disabled={saving}>
              Cancel
            </Button>
            <Button onClick={() => void handleSave()} disabled={saving}>
              {saving ? "Saving…" : "Save"}
            </Button>
          </div>
        </div>
      )}
    </>
  );
}

export function SceneEditDialog({
  scene,
  open,
  onClose,
  onSaved,
  onDeleted,
}: SceneEditDialogProps) {
  if (!open || !scene) return null;

  return (
    <div className="fixed inset-0 z-[100] flex items-center justify-center bg-black/60 p-4">
      <div
        role="dialog"
        aria-modal="true"
        className="max-h-[92dvh] w-full max-w-md overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-card)] p-4 shadow-xl"
      >
        <SceneEditForm
          key={scene.id}
          scene={scene}
          onClose={onClose}
          onSaved={onSaved}
          onDeleted={onDeleted}
        />
      </div>
    </div>
  );
}
