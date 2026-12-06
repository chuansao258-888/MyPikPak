import { useCallback, useEffect, useState } from "react";
import type { CollectionWorksPort, WorkDetail } from "../../../domain/collectionWorks";

export function useWorkDetail(port: CollectionWorksPort | undefined, sessionId: string, folderId: string | null) {
  const [detail, setDetail] = useState<WorkDetail | null>(null);
  const [error, setError] = useState(false);
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    let active = true;
    if (!folderId || !port) { setDetail(null); return; }
    void port.workDetail({ expectedSessionId: sessionId, folderId }).then((value) => { if (active) { setDetail(value); setError(false); } }).catch(() => { if (active) setError(true); });
    return () => { active = false; };
  }, [port, sessionId, folderId, revision]);
  const refresh = useCallback(() => setRevision((value) => value + 1), []);
  return { detail: detail?.folderId === folderId ? detail : null, error, refresh };
}
