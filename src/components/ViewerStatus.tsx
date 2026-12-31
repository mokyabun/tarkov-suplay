import { useSyncExternalStore } from "react";
import { isConnected, subscribeConnection } from "../platform/bridge";

export function ViewerStatus() {
  const connected = useSyncExternalStore(subscribeConnection, isConnected);
  if (connected) return null;
  return (
    <div className="viewer-offline" role="status">
      연결 끊김 · PC에 다시 연결하는 중...
    </div>
  );
}
