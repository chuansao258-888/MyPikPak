import { useCallback, useEffect, useState } from "react";
import type { LibraryPort, LibraryRoot } from "../../../domain/library";
import { rootsSnapshot } from "../domain/snapshot";
import { LIBRARY_IMPORT_FAILED, LIBRARY_ROOTS_CHANGED, LIBRARY_ROOTS_OPTIMISTIC } from "../../../app/WorkspacePages/libraryImport";

function optimisticRoots(current: LibraryRoot[], folderIds: string[]) {
  const known = new Set(current.map((root) => root.rootId));
  return [...current, ...folderIds.filter((id) => !known.has(id)).map((rootId) => ({ rootId, contentKind: "jav" as const, addedAtMs: Date.now() }))];
}

export function useLibraryRoots(port: LibraryPort, sessionId: string, accountKey: string, onError: (message: string) => void) {
  const [roots, setRoots] = useState<LibraryRoot[]>(() => rootsSnapshot.read(accountKey));
  const reload = useCallback(async () => {
    const next = await port.rootsList({ expectedSessionId: sessionId });
    setRoots(next);
    rootsSnapshot.write(accountKey, next);
  }, [accountKey, port, sessionId]);
  useEffect(() => { void reload().catch(() => undefined); }, [reload]);
  useEffect(() => {
    const refresh = () => { void reload().catch(() => undefined); };
    const optimistic = (event: Event) => {
      const ids = (event as CustomEvent<{ folderIds: string[] }>).detail?.folderIds ?? [];
      setRoots((current) => { const next = optimisticRoots(current, ids); rootsSnapshot.write(accountKey, next); return next; });
    };
    const failed = (event: Event) => {
      const message = (event as CustomEvent<{ message?: string }>).detail?.message;
      if (message) onError(message);
    };
    window.addEventListener(LIBRARY_ROOTS_CHANGED, refresh);
    window.addEventListener(LIBRARY_ROOTS_OPTIMISTIC, optimistic);
    window.addEventListener(LIBRARY_IMPORT_FAILED, failed);
    return () => {
      window.removeEventListener(LIBRARY_ROOTS_CHANGED, refresh);
      window.removeEventListener(LIBRARY_ROOTS_OPTIMISTIC, optimistic);
      window.removeEventListener(LIBRARY_IMPORT_FAILED, failed);
    };
  }, [accountKey, onError, reload]);
  return { roots, setRoots, reload };
}
