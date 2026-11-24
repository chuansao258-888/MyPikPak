import { useEffect, useState } from "react";
import type { CloudPort, CloudPortError, CloudSnapshot } from "../state/types";

export function useCloudSnapshot(port: CloudPort | undefined, sessionId: string | null) {
  const [snapshot, setSnapshot] = useState<CloudSnapshot | null>(null);
  const [error, setError] = useState<CloudPortError | null>(null);

  useEffect(() => {
    setSnapshot(null);
    setError(null);
    if (!port || !sessionId) return;
    return port.subscribe({
      expectedSessionId: sessionId,
      onEvent: (next) => setSnapshot(next),
      onError: (failure) => setError(failure),
    });
  }, [port, sessionId]);

  return { snapshot, snapshotError: error };
}
