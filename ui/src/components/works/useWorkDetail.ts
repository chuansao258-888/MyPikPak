import { useCallback, useEffect, useState } from "react";
export function useWorkDetail<TDetail extends { folderId: string }>(port: { workDetail(input: { expectedSessionId: string; folderId: string }): Promise<TDetail> } | undefined, sessionId: string, folderId: string | null) {
  const [detail, setDetail] = useState<TDetail | null>(null);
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
