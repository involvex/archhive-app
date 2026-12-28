import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "@tanstack/react-router";
import { getAllShortcuts, type Shortcut } from "@/lib/shortcuts/registry";
import { fuzzyFilter } from "@/lib/shortcuts/fuzzy";
import { ShortcutBadge } from "@/components/ui/shortcut-badge";
import { api } from "@/lib/api/client";
import type { Performer, Scene, Tag } from "@/lib/types";
import {
  Search,
  Home,
  Compass,
  Library,
  Radio,
  Download,
  Copy,
  Settings,
  Folder,
  User,
  Tag as TagIcon,
  Clapperboard,
  ScanSearch,
} from "lucide-react";

interface PaletteItem {
  id: string;
  label: string;
  category: string;
  icon?: React.ReactNode;
  shortcut?: string;
  action: () => void;
}

type ListEntry = PaletteItem | Shortcut;

const NAV_LINKS = [
  {
    id: "nav-home",
    label: "Home",
    path: "/",
    icon: <Home className="h-4 w-4" />,
    shortcut: "Ctrl+1",
  },
  {
    id: "nav-browse",
    label: "Browse",
    path: "/browse",
    icon: <Compass className="h-4 w-4" />,
    shortcut: "Ctrl+2",
  },
  {
    id: "nav-library",
    label: "Library",
    path: "/library",
    icon: <Library className="h-4 w-4" />,
    shortcut: "Ctrl+3",
  },
  {
    id: "nav-live",
    label: "Live",
    path: "/live",
    icon: <Radio className="h-4 w-4" />,
    shortcut: "Ctrl+4",
  },
  {
    id: "nav-downloads",
    label: "Downloads",
    path: "/downloads",
    icon: <Download className="h-4 w-4" />,
    shortcut: "Ctrl+5",
  },
  {
    id: "nav-settings",
    label: "Settings",
    path: "/settings",
    icon: <Settings className="h-4 w-4" />,
    shortcut: "Ctrl+6",
  },
  {
    id: "nav-duplicates",
    label: "Duplicates",
    path: "/duplicates",
    icon: <Copy className="h-4 w-4" />,
    shortcut: "Ctrl+7",
  },
];

function isShortcut(item: ListEntry): item is Shortcut {
  return "keys" in item && typeof (item as Shortcut).keys === "string";
}

export function CommandPalette() {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [scenes, setScenes] = useState<Scene[]>([]);
  const [performers, setPerformers] = useState<Performer[]>([]);
  const [tags, setTags] = useState<Tag[]>([]);
  const [libraryReady, setLibraryReady] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const navigate = useNavigate();

  const shortcuts = useMemo(() => (open ? getAllShortcuts() : []), [open]);

  const navItems: PaletteItem[] = useMemo(
    () =>
      NAV_LINKS.map((link) => ({
        id: link.id,
        label: link.label,
        category: "Navigation",
        icon: link.icon,
        shortcut: link.shortcut,
        action: () => {
          setOpen(false);
          setTimeout(() => navigate({ to: link.path }), 10);
        },
      })),
    [navigate],
  );

  const actionItems: PaletteItem[] = useMemo(
    () => [
      {
        id: "action-new-download",
        label: "New download (Ctrl+N)",
        category: "Actions",
        icon: <Download className="h-4 w-4" />,
        action: () => {
          setOpen(false);
          setTimeout(() => navigate({ to: "/browse/by-url" }), 10);
        },
      },
      {
        id: "action-scan-library",
        label: "Scan library",
        category: "Actions",
        icon: <Folder className="h-4 w-4" />,
        action: () => {
          setOpen(false);
          void api.scanLibrary();
        },
      },
      {
        id: "action-find-tools",
        label: "Find tools",
        category: "Actions",
        icon: <ScanSearch className="h-4 w-4" />,
        action: () => {
          setOpen(false);
          setTimeout(() => navigate({ to: "/browse/find" }), 10);
        },
      },
    ],
    [navigate],
  );

  const commandItems = useMemo(() => [...navItems, ...actionItems], [navItems, actionItems]);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- reset cache flag when palette opens
    setLibraryReady(false);
    void (async () => {
      try {
        const [s, p, t] = await Promise.all([
          api.listScenes(undefined, "name", 200),
          api.listPerformers(),
          api.listTags(),
        ]);
        if (cancelled) return;
        setScenes(s);
        setPerformers(p);
        setTags(t);
        setLibraryReady(true);
      } catch {
        if (!cancelled) {
          setScenes([]);
          setPerformers([]);
          setTags([]);
          setLibraryReady(true);
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [open]);

  const libraryItems: PaletteItem[] = useMemo(() => {
    const q = query.trim();
    if (!q || !libraryReady) return [];

    const sceneHits = fuzzyFilter(scenes, q, (s) => s.title, 6).map((s) => ({
      id: `scene-${s.id}`,
      label: s.title,
      category: "Scenes",
      icon: <Clapperboard className="h-4 w-4" />,
      action: () => {
        setOpen(false);
        setTimeout(() => navigate({ to: "/library/scenes", search: { q: s.title } }), 10);
      },
    }));

    const performerHits = fuzzyFilter(
      performers,
      q,
      (p) => [p.name, ...(p.aliases ?? [])].join(" "),
      4,
    ).map((p) => ({
      id: `performer-${p.id}`,
      label: p.name,
      category: "Performers",
      icon: <User className="h-4 w-4" />,
      action: () => {
        setOpen(false);
        setTimeout(
          () =>
            navigate({
              to: "/library/performers/$performerId",
              params: { performerId: p.id },
            }),
          10,
        );
      },
    }));

    const tagHits = fuzzyFilter(tags, q, (t) => t.name, 4).map((t) => ({
      id: `tag-${t.id}`,
      label: t.name,
      category: "Tags",
      icon: <TagIcon className="h-4 w-4" />,
      action: () => {
        setOpen(false);
        setTimeout(() => navigate({ to: "/library/tags/$tagId", params: { tagId: t.id } }), 10);
      },
    }));

    return [...sceneHits, ...performerHits, ...tagHits];
  }, [query, libraryReady, scenes, performers, tags, navigate]);

  const filtered: ListEntry[] = useMemo(() => {
    const q = query.toLowerCase().trim();
    if (!q) {
      // Empty query: unique command list (shortcuts already cover nav/actions).
      return shortcuts;
    }
    const cmdHits = fuzzyFilter(commandItems, q, (item) => `${item.label} ${item.category}`, 12);
    const shortcutHits = fuzzyFilter(shortcuts, q, (s) => `${s.label} ${s.category}`, 8);
    return [...libraryItems, ...cmdHits, ...shortcutHits];
  }, [shortcuts, commandItems, libraryItems, query]);

  useEffect(() => {
    if (!open) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- reset selection when palette opens
    setSelectedIdx(0);
    setQuery("");
    setTimeout(() => inputRef.current?.focus(), 50);
  }, [open]);

  useEffect(() => {
    function onOpen() {
      setOpen(true);
    }
    window.addEventListener("shortcut:cmd-palette", onOpen);
    return () => window.removeEventListener("shortcut:cmd-palette", onOpen);
  }, []);

  const execute = useCallback((item: PaletteItem) => {
    setOpen(false);
    setTimeout(() => item.action(), 10);
  }, []);

  const executeShortcut = useCallback((s: Shortcut) => {
    setOpen(false);
    setTimeout(() => s.action(), 10);
  }, []);

  function handleKeyDown(e: React.KeyboardEvent) {
    if (e.key === "Escape") {
      setOpen(false);
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setSelectedIdx((i) => Math.min(i + 1, Math.max(filtered.length - 1, 0)));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setSelectedIdx((i) => Math.max(i - 1, 0));
    } else if (e.key === "Enter" && filtered[selectedIdx]) {
      const item = filtered[selectedIdx];
      if (isShortcut(item)) {
        executeShortcut(item);
      } else {
        execute(item);
      }
    }
  }

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center pt-[15vh]"
      onClick={() => setOpen(false)}
    >
      <div className="fixed inset-0 bg-black/50 backdrop-blur-sm" />
      <div
        className="relative z-50 w-full max-w-md overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-card)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center border-b border-[var(--color-border)] px-3">
          <Search className="h-4 w-4 shrink-0 text-[var(--color-muted-foreground)]" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIdx(0);
            }}
            onKeyDown={handleKeyDown}
            placeholder="Jump to scene, performer, tag, or command…"
            className="flex-1 bg-transparent py-3 px-2 text-sm outline-none placeholder:text-[var(--color-muted-foreground)]"
          />
        </div>
        <div ref={listRef} className="max-h-72 overflow-y-auto p-1">
          {filtered.length === 0 && (
            <p className="py-6 text-center text-sm text-[var(--color-muted-foreground)]">
              {query.trim() && !libraryReady ? "Searching library…" : "No matches"}
            </p>
          )}
          {filtered.map((item, i) => {
            const shortcut = isShortcut(item);
            const icon = shortcut ? undefined : item.icon;
            const category = shortcut ? item.category : item.category;
            const label = shortcut ? item.label : item.label;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => (shortcut ? executeShortcut(item) : execute(item))}
                onMouseEnter={() => setSelectedIdx(i)}
                className={`flex w-full items-center justify-between rounded-md px-3 py-2 text-sm transition-colors ${
                  i === selectedIdx
                    ? "bg-[var(--color-accent)] text-[var(--color-accent-foreground)]"
                    : "text-[var(--color-foreground)]"
                }`}
              >
                <span className="flex min-w-0 items-center gap-2">
                  {icon}
                  <span className="shrink-0 text-xs text-[var(--color-muted-foreground)]">
                    {category}
                  </span>
                  <span className="truncate">{label}</span>
                </span>
                {shortcut && <ShortcutBadge keys={item.keys} />}
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}
