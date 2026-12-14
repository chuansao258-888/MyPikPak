import { useEffect, useRef } from "react";
import type { LibraryChanged } from "../../../domain/library";
import { useLibraryImportStatus } from "../../../app/WorkspacePages/libraryImportStatus";

export function useLibraryChanged(sessionId: string, onChanged: (event: LibraryChanged, imported: boolean) => void) {
  const snapshot = useLibraryImportStatus(sessionId);
  const callback = useRef(onChanged);
  callback.current = onChanged;
  useEffect(() => {
    if (snapshot.event) callback.current(snapshot.event, snapshot.imported);
  }, [snapshot.revision]);
  return snapshot;
}
