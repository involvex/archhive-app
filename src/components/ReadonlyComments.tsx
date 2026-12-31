import { useEffect, useState } from "react";
import { MessageSquare, ThumbsUp } from "lucide-react";
import { api } from "@/lib/api/client";
import type { MediaCommentsResult } from "@/lib/types";
import { Button } from "@/components/ui/button";

interface ReadonlyCommentsProps {
  /** Source page URL whose comments to show. Null/empty hides the section. */
  url?: string | null;
  /** Master opt-in (R49). When false the section renders nothing and fetches nothing. */
  enabled: boolean;
}

function formatPostedAt(raw: string): string {
  const date = new Date(raw);
  if (Number.isNaN(date.getTime())) return raw;
  return date.toLocaleString(undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/**
 * Read-only site comments (R49) for browse-detail and scene-detail views.
 *
 * Fetching is a pure read on both sides (no watch progress, recents, or
 * storage writes), so the section is safe during incognito sessions and
 * behind App Lock. Comment text is rendered as a React text node only —
 * never `dangerouslySetInnerHTML` — and the backend already strips markup,
 * so scraped payloads cannot execute.
 */
interface FetchState {
  /** `${url}#${attempt}` the response belongs to; stale keys read as loading. */
  key: string;
  result: MediaCommentsResult | null;
  error: string | null;
}

export function ReadonlyComments({ url, enabled }: ReadonlyCommentsProps) {
  const [fetchState, setFetchState] = useState<FetchState | null>(null);
  const [attempt, setAttempt] = useState(0);

  const target = url?.trim() ?? "";
  const key = `${target}#${attempt}`;

  useEffect(() => {
    if (!enabled || !target) return;
    let cancelled = false;
    void api
      .resolveMediaComments(target)
      .then((data) => {
        if (!cancelled) setFetchState({ key, result: data, error: null });
      })
      .catch((e: unknown) => {
        if (!cancelled) {
          setFetchState({
            key,
            result: null,
            error: e instanceof Error ? e.message : "Failed to load comments",
          });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [enabled, target, attempt, key]);

  if (!enabled || !target) return null;

  const current = fetchState?.key === key ? fetchState : null;
  const loading = current === null;
  const result = current?.result ?? null;
  const error = current?.error ?? null;
  const count = result?.supported ? result.comments.length : 0;

  return (
    <section aria-label="Comments" className="mt-4 space-y-2">
      <h4 className="flex items-center gap-1.5 text-sm font-medium">
        <MessageSquare className="h-4 w-4" />
        Comments
        {result?.supported && count > 0 ? (
          <span className="text-xs text-[var(--color-muted-foreground)]">({count})</span>
        ) : null}
      </h4>

      {loading && <p className="text-sm text-[var(--color-muted-foreground)]">Loading comments…</p>}

      {!loading && error && (
        <div className="space-y-2">
          <p className="text-sm text-red-500">{error}</p>
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="min-h-11"
            onClick={() => setAttempt((n) => n + 1)}
          >
            Retry
          </Button>
        </div>
      )}

      {!loading && !error && result && !result.supported && (
        <p className="text-sm text-[var(--color-muted-foreground)]">
          Comments aren’t enabled for this site. Opt in under Settings → Privacy → Read-only
          comments.
        </p>
      )}

      {!loading && !error && result?.supported && result.comments.length === 0 && (
        <p className="text-sm text-[var(--color-muted-foreground)]">No comments yet.</p>
      )}

      {!loading && !error && result?.supported && result.comments.length > 0 && (
        <ul className="space-y-2">
          {result.comments.map((comment, index) => (
            <li
              key={`${comment.author}-${index}`}
              className="rounded-md border border-[var(--color-border)] p-3"
            >
              <div className="flex flex-wrap items-baseline gap-x-2 text-xs">
                <span className="font-medium text-sm">{comment.author}</span>
                {comment.posted_at ? (
                  <span className="text-[var(--color-muted-foreground)]">
                    {formatPostedAt(comment.posted_at)}
                  </span>
                ) : null}
                {comment.likes != null ? (
                  <span className="inline-flex items-center gap-1 text-[var(--color-muted-foreground)]">
                    <ThumbsUp className="h-3 w-3" />
                    {comment.likes}
                  </span>
                ) : null}
              </div>
              <p className="mt-1 whitespace-pre-wrap break-words text-sm">{comment.text}</p>
            </li>
          ))}
        </ul>
      )}

      <p className="text-xs text-[var(--color-muted-foreground)]">
        Read-only — comments are fetched from the source site and cannot be posted to from ArcHive.
      </p>
    </section>
  );
}
