import { useEffect, useRef, useState } from "react";
function createWindow<TSummary>(sessionId: string) {
  return { sessionId, visible: [] as string[], sequence: 0, revisions: new Map<string, number>(), summaries: {} as Record<string, TSummary> };
}

/** Shared bounded COL-3b summary reader for every poster wall. */
export function useWorkSummaries<TSummary extends { folderId: string }>(port: { workSummaries(input: { expectedSessionId: string; folderIds: string[] }): Promise<TSummary[]> } | undefined, sessionId: string, entries: readonly { id: string; kind: string }[]) {
  const window = useRef(createWindow<TSummary>(sessionId));
  if (window.current.sessionId !== sessionId) window.current = createWindow<TSummary>(sessionId);
  const [snapshot, setSnapshot] = useState<{ sessionId: string; summaries: Record<string, TSummary> }>({ sessionId, summaries: {} });
  useEffect(() => () => { window.current.sequence++; }, []);

  const request = (ids: string[], visibleSequence: number) => {
    if (!port) return;
    const active = window.current;
    for (let offset = 0; offset < ids.length; offset += 500) {
      const batch = ids.slice(offset, offset + 500);
      const revisions = new Map(batch.map((id) => {
        const revision = (active.revisions.get(id) ?? 0) + 1;
        active.revisions.set(id, revision);
        return [id, revision];
      }));
      void port.workSummaries({ expectedSessionId: sessionId, folderIds: batch }).then((rows) => {
        if (window.current !== active || active.sequence !== visibleSequence) return;
        const accepted = rows.filter(({ folderId }) => revisions.get(folderId) === active.revisions.get(folderId));
        if (!accepted.length) return;
        active.summaries = { ...active.summaries, ...Object.fromEntries(accepted.map((row) => [row.folderId, row])) };
        setSnapshot({ sessionId, summaries: active.summaries });
      }).catch(() => undefined);
    }
  };

  const onVisibleIds = (ids: readonly string[]) => {
    const next = [...new Set(ids)];
    const active = window.current;
    if (next.length === active.visible.length && next.every((id, index) => id === active.visible[index])) return;
    active.visible = next;
    request(next.filter((id) => !active.summaries[id]), ++active.sequence);
  };

  const onVisible = (start: number, end: number) => {
    onVisibleIds(entries.slice(Math.max(0, start), end + 1).filter((entry) => entry.kind === "folder").map((entry) => entry.id));
  };

  const refreshAffected = (ids: string[]) => {
    const active = window.current;
    const affected = new Set(ids);
    const invalidated = active.visible.filter((id) => affected.has(id));
    active.summaries = Object.fromEntries(Object.entries(active.summaries).filter(([id]) => !affected.has(id)));
    if (invalidated.length) request(invalidated, active.sequence);
  };

  return { summaries: snapshot.sessionId === sessionId ? snapshot.summaries : {}, onVisible, onVisibleIds, refreshAffected };
}
