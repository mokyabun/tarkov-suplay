import { useEffect, useRef } from "react";
import { invoke, IS_VIEWER } from "../platform/bridge";
import { QuestProgress } from "../types/quest";

const POLL_MS = 10_000;

/** Key order varies between responses, so a plain JSON string comparison is not enough. */
function sameJson(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (!a || !b || typeof a !== "object" || typeof b !== "object") return false;
  const x = a as Record<string, unknown>;
  const y = b as Record<string, unknown>;
  const keys = Object.keys(x);
  return (
    keys.length === Object.keys(y).length &&
    keys.every((k) => k in y && sameJson(x[k], y[k]))
  );
}

/**
 * Quest progress changes on the PC emit no event, so the viewer polls for them.
 * `progress` keeps its identity when nothing changed; otherwise the map would redraw its pins and
 * close an open tooltip on every poll.
 */
export function useViewerProgressSync(
  catalogMode: string | undefined,
  setProgress: (update: (prev: QuestProgress) => QuestProgress) => void,
  loadCatalog: (forceRefresh: boolean) => Promise<void>
) {
  const catalogModeRef = useRef(catalogMode);
  catalogModeRef.current = catalogMode;

  useEffect(() => {
    if (!IS_VIEWER) return;

    const poll = async () => {
      if (document.visibilityState !== "visible") return;
      try {
        const next = await invoke<QuestProgress>("get_quest_progress");
        setProgress((prev) => (sameJson(prev, next) ? prev : next));
        const loadedMode = catalogModeRef.current;
        if (loadedMode && loadedMode !== next.gameMode) await loadCatalog(false);
      } catch {
        // The connection indicator already reports an unreachable PC.
      }
    };

    const timer = window.setInterval(poll, POLL_MS);
    document.addEventListener("visibilitychange", poll);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", poll);
    };
  }, [setProgress, loadCatalog]);
}
