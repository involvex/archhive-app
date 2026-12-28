import { createFileRoute } from "@tanstack/react-router";
import { useCallback, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { toast } from "react-hot-toast";
import { Copy, ExternalLink, History, ImagePlus, Search } from "lucide-react";
import { Card, CardContent } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { openExternal } from "@/lib/external";
import { isTauri } from "@/lib/tauri";
import { blobFromFindPick, copyFindImageBlob, copyFindText } from "@/lib/find-tools/clipboard";
import {
  isFindClipName,
  isFindImageName,
  murmurFindUrl,
  murmurHomeUrl,
  normalizeFindQuery,
  saucematchUrl,
  whosHomeUrl,
  whosTextSearchUrl,
} from "@/lib/find-tools/links";
import { appendFindRecent, loadFindRecent, type FindRecentEntry } from "@/lib/find-tools/recent";

export const Route = createFileRoute("/browse/find")({
  component: FindToolsPage,
  validateSearch: (search: Record<string, unknown>): { q?: string } => {
    const q = search.q;
    return typeof q === "string" && q.trim() ? { q: q.trim() } : {};
  },
});

interface PickedFile {
  name: string;
  path?: string;
  file?: File;
}

const FILE_ACCEPT = "image/*,.gif,video/mp4,video/webm,video/quicktime,.mp4,.mov,.webm,.mkv";

function basename(path: string): string {
  const parts = path.split(/[/\\]/);
  return parts[parts.length - 1] || path;
}

function FindToolsPage() {
  const { q: seed } = Route.useSearch();
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState(seed ?? "");
  const [querySeed, setQuerySeed] = useState(seed ?? "");
  const [recent, setRecent] = useState<FindRecentEntry[]>(() => loadFindRecent());
  const [picked, setPicked] = useState<PickedFile | null>(null);
  const [fileNote, setFileNote] = useState("");
  const [busy, setBusy] = useState(false);

  if (querySeed !== (seed ?? "")) {
    setQuerySeed(seed ?? "");
    setQuery(seed ?? "");
  }

  const trimmed = normalizeFindQuery(query);

  const rememberQuery = useCallback((value: string) => {
    const q = normalizeFindQuery(value);
    if (!q) return;
    setRecent((prev) => appendFindRecent(prev, { query: q, at: new Date().toISOString() }));
  }, []);

  const openUrl = useCallback(async (url: string) => {
    try {
      await openExternal(url);
    } catch (e) {
      toast.error(e instanceof Error ? e.message : "Could not open the site");
    }
  }, []);

  const copyQuery = useCallback(async () => {
    if (!trimmed) return false;
    const ok = await copyFindText(trimmed);
    if (ok) toast.success("Query copied");
    else toast.error("Could not copy the query — paste it on the site yourself");
    return ok;
  }, [trimmed]);

  const openMurmur = useCallback(async () => {
    if (!trimmed) return;
    rememberQuery(trimmed);
    await copyQuery();
    await openUrl(murmurHomeUrl());
  }, [copyQuery, openUrl, rememberQuery, trimmed]);

  const openMurmurFind = useCallback(async () => {
    const url = murmurFindUrl(trimmed);
    if (!url) return;
    rememberQuery(trimmed);
    await openUrl(url);
  }, [openUrl, rememberQuery, trimmed]);

  const openWhosText = useCallback(async () => {
    const url = whosTextSearchUrl(trimmed);
    if (!url) {
      rememberQuery(trimmed);
      await copyQuery();
      await openUrl(whosHomeUrl());
      return;
    }
    rememberQuery(trimmed);
    await openUrl(url);
  }, [copyQuery, openUrl, rememberQuery, trimmed]);

  const applyPick = useCallback(async (next: PickedFile) => {
    setPicked(next);
    const image = isFindImageName(next.name, next.file?.type ?? "");
    const clip = isFindClipName(next.name, next.file?.type ?? "");
    if (image) {
      const blob = await blobFromFindPick(next);
      const copied = blob ? await copyFindImageBlob(blob) : false;
      setFileNote(
        copied
          ? "Image copied. Open SauceMatch or whos.tv and paste with Ctrl+V."
          : "Could not copy the image. Open the site and drop or paste the file.",
      );
      return;
    }
    if (clip) {
      setFileNote(
        next.path
          ? `Clip selected. Open SauceMatch or whos.tv and drop this file: ${next.path}`
          : "Clip selected. Open SauceMatch or whos.tv and drop the file.",
      );
      return;
    }
    setFileNote("Open SauceMatch or whos.tv and drop or paste the file.");
  }, []);

  const pickFile = useCallback(async () => {
    if (isTauri()) {
      setBusy(true);
      try {
        const selected = await open({
          multiple: false,
          title: "Choose a screenshot, GIF, or clip",
          filters: [
            {
              name: "Media",
              extensions: ["jpg", "jpeg", "png", "webp", "gif", "bmp", "mp4", "mov", "webm", "mkv"],
            },
          ],
        });
        if (typeof selected === "string" && selected.trim()) {
          await applyPick({ name: basename(selected), path: selected });
        }
      } catch (e) {
        toast.error(e instanceof Error ? e.message : "File picker failed");
      } finally {
        setBusy(false);
      }
      return;
    }
    fileInputRef.current?.click();
  }, [applyPick]);

  const copyPickedImage = useCallback(async () => {
    if (!picked) return;
    const blob = await blobFromFindPick(picked);
    const copied = blob ? await copyFindImageBlob(blob) : false;
    if (copied) {
      setFileNote("Image copied. Open SauceMatch or whos.tv and paste with Ctrl+V.");
      toast.success("Image copied");
    } else {
      toast.error("Could not copy the image — drop or paste the file on the site");
    }
  }, [picked]);

  return (
    <div className="space-y-6">
      <div>
        <h2 className="text-2xl font-bold">Find</h2>
        <p className="text-sm text-[var(--color-muted-foreground)]">
          Hand a query or screenshot to Murmur, SauceMatch, or whos.tv. Search runs on those sites,
          not inside ArcHive.
        </p>
      </div>

      <Card>
        <CardContent className="space-y-3 p-4">
          <label className="flex flex-col gap-1 text-xs font-medium text-[var(--color-muted-foreground)]">
            Query
            <div className="flex flex-col gap-2 sm:flex-row">
              <Input
                placeholder="Describe the scene, performer, or title"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void openMurmur();
                }}
                className="h-10 flex-1"
              />
              <Button
                type="button"
                variant="outline"
                className="h-10 shrink-0"
                disabled={!trimmed}
                onClick={() => void copyQuery()}
              >
                <Copy className="h-4 w-4 sm:mr-2" />
                <span className="hidden sm:inline">Copy</span>
              </Button>
            </div>
          </label>
          <div className="flex flex-wrap gap-2">
            <Button type="button" disabled={!trimmed} onClick={() => void openMurmur()}>
              <Search className="h-4 w-4 mr-1.5" />
              Open Murmur
            </Button>
            <Button
              type="button"
              variant="outline"
              disabled={!trimmed}
              onClick={() => void openMurmurFind()}
            >
              <ExternalLink className="h-4 w-4 mr-1.5" />
              Murmur Find
            </Button>
            <Button
              type="button"
              variant="outline"
              disabled={!trimmed}
              onClick={() => void openWhosText()}
            >
              <ExternalLink className="h-4 w-4 mr-1.5" />
              whos.tv search
            </Button>
          </div>
          <p className="text-xs text-[var(--color-muted-foreground)]">
            Murmur keyword search has no query URL, so ArcHive copies the text and opens the
            homepage. Murmur Find and whos.tv text search take the query in the link.
          </p>
        </CardContent>
      </Card>

      <Card>
        <CardContent className="space-y-3 p-4">
          <div className="flex items-center gap-2 text-sm font-medium">
            <ImagePlus className="h-4 w-4" />
            Screenshot or clip
          </div>
          <p className="text-xs text-[var(--color-muted-foreground)]">
            SauceMatch and whos.tv search from a file you drop or paste. ArcHive does not upload the
            file.
          </p>
          <input
            ref={fileInputRef}
            type="file"
            accept={FILE_ACCEPT}
            className="sr-only"
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              if (file) void applyPick({ name: file.name, file });
            }}
          />
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              variant="secondary"
              disabled={busy}
              onClick={() => void pickFile()}
            >
              Choose file
            </Button>
            {picked && isFindImageName(picked.name, picked.file?.type ?? "") && (
              <Button type="button" variant="outline" onClick={() => void copyPickedImage()}>
                <Copy className="h-4 w-4 mr-1.5" />
                Copy image
              </Button>
            )}
            <Button type="button" variant="outline" onClick={() => void openUrl(saucematchUrl())}>
              <ExternalLink className="h-4 w-4 mr-1.5" />
              Open SauceMatch
            </Button>
            <Button type="button" variant="outline" onClick={() => void openUrl(whosHomeUrl())}>
              <ExternalLink className="h-4 w-4 mr-1.5" />
              Open whos.tv
            </Button>
          </div>
          {picked && (
            <p className="truncate text-xs text-[var(--color-muted-foreground)]">
              Selected: {picked.path ?? picked.name}
            </p>
          )}
          {fileNote && <p className="text-xs text-[var(--color-muted-foreground)]">{fileNote}</p>}
        </CardContent>
      </Card>

      {recent.length > 0 && (
        <Card>
          <CardContent className="space-y-2 p-4">
            <div className="flex items-center gap-2 text-sm font-medium">
              <History className="h-4 w-4" />
              Recent
            </div>
            <div className="flex flex-wrap gap-1.5">
              {recent.map((row, i) => (
                <button
                  key={`${row.query}-${row.at}-${i}`}
                  type="button"
                  onClick={() => setQuery(row.query)}
                  className="rounded-full bg-[var(--color-secondary)] px-3 py-1 text-xs hover:bg-[var(--color-muted)]"
                >
                  {row.query}
                </button>
              ))}
            </div>
          </CardContent>
        </Card>
      )}
    </div>
  );
}
