import { useState } from "react";
import { Link } from "@tanstack/react-router";
import { Compass, History } from "lucide-react";
import { SceneCard } from "@/components/SceneCard";
import { ScenePlayerDialog } from "@/components/ScenePlayerDialog";
import { EmptyState } from "@/components/EmptyState";
import { Button } from "@/components/ui/button";
import { sceneThumbUrl, isVideoScene } from "@/lib/mediaUrl";
import { continueWatchingScenes, watchFor, type WatchMap } from "@/lib/watch";
import type { Scene } from "@/lib/types";

interface ContinueWatchingRailProps {
  /** Live library scenes — progress rows for missing ids are dropped. */
  scenes: Scene[];
  watchMap: WatchMap;
  max?: number;
  /** False until scenes and watch progress have both settled. */
  ready?: boolean;
  onPlaybackClose?: () => void;
}

/**
 * "Continue watching" from `watch_history`: started and not finished,
 * newest `updated_at` first. Empty state points at Browse.
 */
export function ContinueWatchingRail({
  scenes,
  watchMap,
  max = 12,
  ready = true,
  onPlaybackClose,
}: ContinueWatchingRailProps) {
  const [playerScene, setPlayerScene] = useState<Scene | null>(null);
  const [playerIndex, setPlayerIndex] = useState(0);

  if (!ready) return null;

  const visible = continueWatchingScenes(scenes, [...watchMap.values()], max);
  const videoScenes = scenes.filter(isVideoScene);

  // Library empty: skip the rail so Home's "No Scenes Yet" is the only Browse CTA.
  if (visible.length === 0 && scenes.length === 0) return null;

  function handlePlay(scene: Scene) {
    const idx = videoScenes.findIndex((s) => s.id === scene.id);
    if (idx === -1) {
      setPlayerScene(scene);
      setPlayerIndex(0);
      return;
    }
    setPlayerIndex(idx);
    setPlayerScene(scene);
  }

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
      {visible.length === 0 ? (
        <EmptyState
          icon={<History className="h-8 w-8" />}
          title="Nothing to continue"
          description="Play a scene partway through and it will show up here."
          action={
            <Button asChild size="sm">
              <Link to="/browse">
                <Compass className="h-4 w-4 mr-2" />
                Browse
              </Link>
            </Button>
          }
        />
      ) : (
        <div className="grid grid-cols-3 sm:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-3">
          {visible.map((scene) => (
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
        scenes={videoScenes}
        currentIndex={playerIndex}
        open={playerScene !== null}
        onClose={() => {
          setPlayerScene(null);
          onPlaybackClose?.();
        }}
        onNavigate={(scene, idx) => {
          setPlayerScene(scene);
          setPlayerIndex(idx);
        }}
      />
    </div>
  );
}
