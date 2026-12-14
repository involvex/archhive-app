import { useState } from "react";
import { X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { normalizeBlockedTags, BLOCKED_TAGS_CAP } from "@/lib/tagBlocklist";

interface TagBlocklistSettingsProps {
  blockedTags: string[];
  onChange: (tags: string[]) => void | Promise<void>;
}

export function TagBlocklistSettings({ blockedTags, onChange }: TagBlocklistSettingsProps) {
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);

  async function persist(next: string[]) {
    setBusy(true);
    try {
      await onChange(normalizeBlockedTags(next));
    } finally {
      setBusy(false);
    }
  }

  function addTag() {
    const next = normalizeBlockedTags([...blockedTags, draft]);
    // Empty / duplicate drafts leave the list length unchanged.
    if (next.length === blockedTags.length) {
      setDraft("");
      return;
    }
    setDraft("");
    void persist(next);
  }

  function removeTag(tag: string) {
    const key = tag.toLowerCase();
    void persist(blockedTags.filter((t) => t.toLowerCase() !== key));
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle className="text-base">Tag blocklist</CardTitle>
      </CardHeader>
      <CardContent className="space-y-3">
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Hide library and browse cards that carry any of these tags. Use{" "}
          <strong>Show this item</strong> on a placeholder to reveal it for this session only — that
          does not change the blocklist. Recommendation &ldquo;Excluded tags&rdquo; only affect
          ranking, not this filter.
        </p>

        <div className="flex flex-wrap gap-2">
          <Input
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                addTag();
              }
            }}
            placeholder="Add a tag to hide"
            className="min-w-[10rem] flex-1"
            disabled={busy || blockedTags.length >= BLOCKED_TAGS_CAP}
            aria-label="Blocked tag"
          />
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="min-h-11"
            disabled={busy || !draft.trim() || blockedTags.length >= BLOCKED_TAGS_CAP}
            onClick={addTag}
          >
            Add
          </Button>
        </div>

        {blockedTags.length > 0 ? (
          <ul className="flex flex-wrap gap-2">
            {blockedTags.map((tag) => (
              <li
                key={tag.toLowerCase()}
                className="inline-flex items-center gap-1 rounded-md border border-[var(--color-border)] bg-[var(--color-secondary)] px-2 py-1 text-sm"
              >
                <span>{tag}</span>
                <button
                  type="button"
                  className="rounded p-0.5 text-[var(--color-muted-foreground)] hover:text-[var(--color-foreground)]"
                  aria-label={`Remove ${tag}`}
                  disabled={busy}
                  onClick={() => removeTag(tag)}
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-xs text-[var(--color-muted-foreground)]">No blocked tags yet.</p>
        )}
      </CardContent>
    </Card>
  );
}
