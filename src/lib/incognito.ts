import { useIncognitoStore } from "@/lib/stores/incognito";

/** Write kinds that may be blocked while an incognito session is on. */
export type IncognitoWriteKind =
  "watch-progress" | "browse-recent" | "recently-viewed" | "queue" | "favorite";

/**
 * Returns true when an incognito session should skip this kind of write.
 * Queue and favorite (saved-search / follow) stay allowed on purpose.
 */
export function incognitoBlocks(kind: IncognitoWriteKind): boolean {
  if (!useIncognitoStore.getState().enabled) return false;
  switch (kind) {
    case "watch-progress":
    case "browse-recent":
    case "recently-viewed":
      return true;
    case "queue":
    case "favorite":
      return false;
    default: {
      const _exhaustive: never = kind;
      return _exhaustive;
    }
  }
}
