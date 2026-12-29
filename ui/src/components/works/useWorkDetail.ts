import { useCallback, useEffect, useRef, useState } from "react";

type ChangeFeed = (
  input: { expectedSessionId: string },
  onEvent: (event: { parents: (string | null)[] }) => void,
) => () => void;

export function useWorkDetail<TDetail extends { folderId: string; subfolders?: readonly { id: string }[] }>(
  port: { workDetail(input: { expectedSessionId: string; folderId: string }): Promise<TDetail> } | undefined,
  sessionId: string,
  folderId: string | null,
  subscribeChanges?: ChangeFeed,
) {
  const [detail, setDetail] = useState<TDetail | null>(null);
  const [error, setError] = useState(false);
  const [revision, setRevision] = useState(0);
  const shown = useRef(detail);
  shown.current = detail;
  useEffect(() => {
    if (!folderId || !port || !subscribeChanges) return;
    let live = true;
    let queued = false;
    const stop = subscribeChanges({ expectedSessionId: sessionId }, (event) => {
      if (!live || queued) return;
      // The folders inside the work hold files of it too (LC-96 R1).
      const inside = shown.current?.folderId === folderId ? shown.current.subfolders ?? [] : [];
      if (![folderId, ...inside.map((folder) => folder.id)].some((id) => event.parents.includes(id))) return;
      queued = true;
      queueMicrotask(() => {
        if (!live) return;
        queued = false;
        setRevision((value) => value + 1);
      });
    });
    return () => {
      live = false;
      stop();
    };
  }, [folderId, port, sessionId, subscribeChanges]);
  useEffect(() => {
    let active = true;
    if (!folderId || !port) { setDetail(null); return; }
    void port.workDetail({ expectedSessionId: sessionId, folderId }).then((value) => { if (active) { setDetail(value); setError(false); } }).catch(() => { if (active) setError(true); });
    return () => { active = false; };
  }, [port, sessionId, folderId, revision]);
  const refresh = useCallback(() => setRevision((value) => value + 1), []);
  return { detail: detail?.folderId === folderId ? detail : null, error, refresh };
}
