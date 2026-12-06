import { useEffect, useRef, useState } from "react";
import type { CollectionWorksPort, WorkSummary } from "../../../domain/collectionWorks";

const EMPTY: Record<string, WorkSummary> = {};

function createWindow(sessionId: string) {
  return { sessionId, visible: [] as string[], sequence: 0, revisions: new Map<string, number>(), summaries: EMPTY };
}

export function useWorkSummaries(port: CollectionWorksPort | undefined, sessionId: string, entries: readonly { id: string; kind: string }[]) {
  const window = useRef(createWindow(sessionId));
  if (window.current.sessionId !== sessionId) window.current = createWindow(sessionId);
  const [snapshot, setSnapshot] = useState({ sessionId, summaries: EMPTY });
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
        const accepted = rows.filter(({ folderId }) => revisions.has(folderId) && revisions.get(folderId) === active.revisions.get(folderId));
        if (!accepted.length) return;
        active.summaries = { ...active.summaries, ...Object.fromEntries(accepted.map((row) => [row.folderId, row])) };
        setSnapshot({ sessionId, summaries: active.summaries });
      }).catch(() => {});
    }
  };

  const onVisible = (start: number, end: number) => {
    const next = [...new Set(entries.slice(Math.max(0, start), end + 1).filter((entry) => entry.kind === "folder").map((entry) => entry.id))];
    const active = window.current;
    if (next.length === active.visible.length && next.every((id, index) => id === active.visible[index])) return;
    active.visible = next;
    request(next.filter((id) => !active.summaries[id]), ++active.sequence);
  };

  const refreshAffected = (ids: string[]) => {
    const active = window.current;
    const affected = new Set(ids);
    const invalidated = active.visible.filter((id) => affected.has(id));
    // C3UI-F20: off-screen affected folders drop their cached summary so they refetch when scrolled back.
    const stale = Object.keys(active.summaries).filter((id) => affected.has(id) && !invalidated.includes(id));
    if (stale.length) active.summaries = Object.fromEntries(Object.entries(active.summaries).filter(([id]) => !stale.includes(id)));
    if (invalidated.length) request(invalidated, active.sequence);
  };

  const readOne = async (id: string) => {
    const active = window.current;
    if (active.summaries[id]) return active.summaries[id];
    const [row] = await port?.workSummaries({ expectedSessionId: sessionId, folderIds: [id] }) ?? [];
    if (row?.folderId === id && window.current === active) {
      active.summaries = { ...active.summaries, [id]: row };
      setSnapshot({ sessionId, summaries: active.summaries });
      return row;
    }
  };

  return { summaries: snapshot.sessionId === sessionId ? snapshot.summaries : EMPTY, onVisible, refreshAffected, readOne };
}
