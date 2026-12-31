/**
 * Drop-in replacement for the Tauri `invoke` / `listen` imports.
 * Inside the overlay it passes through to Tauri. In a normal browser (the read-only LAN viewer)
 * it talks to `src-tauri/src/web_server.rs` instead.
 */
import {
  invoke as tauriInvoke,
  isTauri,
  type InvokeArgs,
} from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";

export const IS_VIEWER = !isTauri();

const READ_ENDPOINTS: Record<string, string> = {
  get_map_configs: "/api/map-configs",
  get_btr_stops: "/api/btr-stops",
  get_raid_snapshot: "/api/raid-snapshot",
  get_player_position: "/api/player-position",
  get_logging_status: "/api/logging-status",
  get_quest_catalog: "/api/quest-catalog",
  get_quest_progress: "/api/quest-progress",
};

/** Commands the app runs by itself that have no meaning in the viewer. */
const LOCAL_RESULTS: Record<string, unknown> = {
  get_shortcut_warnings: [],
  check_app_update: null,
  clear_player_position: null,
};

async function viewerInvoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  if (cmd in LOCAL_RESULTS) return LOCAL_RESULTS[cmd] as T;

  let endpoint = READ_ENDPOINTS[cmd];
  if (cmd === "get_map_svg") {
    const { mapId } = args as { mapId: string };
    endpoint = `/api/map-svg/${encodeURIComponent(mapId)}`;
  }
  if (!endpoint) throw new Error("PC 오버레이에서만 사용할 수 있는 기능입니다.");

  const res = await fetch(endpoint, { cache: "no-store" });
  if (!res.ok) throw new Error((await res.text()) || `HTTP ${res.status}`);
  return (await res.json()) as T;
}

type Handler = (event: { payload: unknown }) => void;

const RETRY_MS = 2_000;
/** The server pings every 10 seconds. */
const SILENCE_LIMIT_MS = 25_000;

const handlers = new Map<string, Set<Handler>>();
const connectionListeners = new Set<() => void>();
let connected = true;
let source: EventSource | null = null;
let retryTimer: number | undefined;
let lastMessageAt = 0;
let started = false;
let currentRaidKey: string | undefined;
let appliedMapRaidKey: string | undefined;

function setConnected(next: boolean) {
  if (connected === next) return;
  connected = next;
  for (const fn of connectionListeners) fn();
}

function dispatch(name: string, payload: unknown) {
  if (name === "raid-state-updated") {
    currentRaidKey = (payload as { raidKey: string }).raidKey;
  } else if (name === "raid-map-detected") {
    // Only resent detections carry a raidKey. Skip them within the same raid so that reconnecting
    // does not override a map the user picked by hand.
    const { raidKey } = payload as { raidKey?: string };
    if (raidKey !== undefined && raidKey === appliedMapRaidKey) return;
    appliedMapRaidKey = raidKey ?? currentRaidKey;
  }
  for (const fn of handlers.get(name) ?? []) fn({ payload });
}

function connect() {
  window.clearTimeout(retryTimer);
  source?.close();
  lastMessageAt = Date.now();

  const es = new EventSource("/api/events");
  source = es;
  const alive = () => {
    lastMessageAt = Date.now();
    setConnected(true);
  };
  es.onopen = alive;
  es.addEventListener("ping", alive);
  for (const name of [
    "raid-state-updated",
    "raid-map-detected",
    "player-position-updated",
  ]) {
    es.addEventListener(name, (e) => {
      alive();
      dispatch(name, JSON.parse((e as MessageEvent<string>).data));
    });
  }
  // Browsers differ in whether they retry a refused connection, so always reconnect ourselves.
  es.onerror = () => {
    es.close();
    setConnected(false);
    window.clearTimeout(retryTimer);
    retryTimer = window.setTimeout(connect, RETRY_MS);
  };
}

function startEvents() {
  if (started) return;
  started = true;
  connect();
  // iPadOS suspends the page while locked; the stream may be dead without an error event.
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") connect();
  });
  window.setInterval(() => {
    if (Date.now() - lastMessageAt > SILENCE_LIMIT_MS) {
      setConnected(false);
      connect();
    }
  }, 5_000);
}

async function viewerListen<T>(
  event: string,
  handler: (event: { payload: T }) => void
): Promise<() => void> {
  const set = handlers.get(event) ?? new Set<Handler>();
  handlers.set(event, set);
  set.add(handler as Handler);
  startEvents();
  return () => {
    set.delete(handler as Handler);
  };
}

export function subscribeConnection(fn: () => void): () => void {
  connectionListeners.add(fn);
  return () => {
    connectionListeners.delete(fn);
  };
}

export const isConnected = () => connected;

export const invoke: <T>(cmd: string, args?: InvokeArgs) => Promise<T> =
  IS_VIEWER ? viewerInvoke : tauriInvoke;

export const listen: <T>(
  event: string,
  handler: (event: { payload: T }) => void
) => Promise<() => void> = IS_VIEWER ? viewerListen : tauriListen;
