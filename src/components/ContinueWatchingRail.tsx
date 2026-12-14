import { useCallback, useEffect, useState } from "react";
import { Link } from "@tanstack/react-router";
import { Compass, History } from "lucide-react";
import { api } from "@/lib/api/client";
import { SceneCard } from "@/components/SceneCard";
import { ScenePlayerDialog } from "@/components/ScenePlayerDialog";
import { EmptyState } from "@/components/EmptyState";
import { Button } from "@/components/ui/button";
import { sceneThumbUrl, isVideoScene } from "@/lib/mediaUrl";
import { selectContinueWatching, toWatchMap, watchFor, type WatchMap } from "@/lib/watch";
import type { Scene, WatchProgress } from "@/lib/types";

/**
 * R42: "Continue watching" rail driven by real watch_history rows
 * (started and not finished), newest first. Resolves scenes via getScene
 * so the rail is not limited to the newest-100 listScenes page.
 */
export function ContinueWatchingRail() {
  const [entries, setEntries] = useState<{ scene: Scene; progress: WatchProgress }[]>([]);
  const [watchMap, setWatchMap] = useState<WatchMap>(new Map());
  const [loading, setLoading] = useState(true);
  const [playerScene, setPlayerScene] = useState<Scene | null>(null);
  const [playerIndex, setPlayerIndex] = useState(0);

  const load = useCallback(async () => {
    try {
      const all = await api.listWatchProgress();
      const map = toWatchMap(all);
      setWatchMap(map);
      const picked = selectContinueWatching(all);
      const resolved = await Promise.all(
        picked.map(async (progress) => {
          try {
            const scene = await api.getScene(progress.scene_id);
            return { scene, progress };
          } catch {
            return null;
          }
        }),
      );
      setEntries(resolved.filter((e): e is { scene: Scene; progress: WatchProgress } => e != null));
    } catch {
      setEntries([]);
      setWatchMap(new Map());
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- mount/reload fetch
    void load();
  }, [load]);

  const playable = entries.map((e) => e.scene).filter(isVideoScene);

  function handlePlay(scene: Scene) {
    const idx = playable.findIndex((s) => s.id === scene.id);
    if (idx === -1) {
      setPlayerScene(scene);
      setPlayerIndex(0);
      return;
    }
    setPlayerIndex(idx);
    setPlayerScene(scene);
  }

  if (loading) return null;

  return (
    <div>
      <div className="mb-3 flex items-center justify-between">
        <h3 className="flex items-center gap-2 text-lg font-semibold">
          <History className="h-4 w-4 text-[var(--color-muted-foreground)]" />
          Continue watching
        </h3>
        <Link
          to="/library/history"
          className="text-xs text-[var(--color-muted-foreground)] hover:text-[var(--color-foreground)]"
        >
          History
        </Link>
      </div>
      {entries.length === 0 ? (
        <EmptyState
          icon={<History className="h-8 w-8" />}
          title="Nothing to continue"
          description="Play a scene from your library, then come back to pick up where you left off."
          action={
            <Button asChild size="sm">
              <Link to="/browse">
                <Compass className="h-4 w-4 mr-2" />
                Browse Sites
              </Link>
            </Button>
          }
          className="py-8"
        />
      ) : (
        <div className="grid grid-cols-3 sm:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-3">
          {entries.map(({ scene }) => (
            <SceneCard
              key={scene.id}
              item={scene}
              thumbSrc={sceneThumbUrl(scene)}
              watch={watchFor(watchMap, scene.id)}
              onClick={(item) => handlePlay(item as Scene)}
            />
          ))}
        </div>
      )}
      <ScenePlayerDialog
        scene={playerScene}
        scenes={playable}
        currentIndex={playerIndex}
        open={playerScene !== null}
        onClose={() => {
          setPlayerScene(null);
          void load();
        }}
        onNavigate={(scene, idx) => {
          setPlayerScene(scene);
          setPlayerIndex(idx);
        }}
      />
    </div>
  );
}
