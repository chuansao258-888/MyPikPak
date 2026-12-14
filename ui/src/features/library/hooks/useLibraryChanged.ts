import { useEffect, useRef } from "react";
import type { LibraryChanged, LibraryImportSnapshot } from "../../../domain/library";

export function useLibraryChanged(snapshot: LibraryImportSnapshot, onChanged: (event: LibraryChanged, imported: boolean) => void) {
  const callback = useRef(onChanged);
  callback.current = onChanged;
  useEffect(() => {
    if (snapshot.event) callback.current(snapshot.event, snapshot.imported);
  }, [snapshot.revision]);
  return snapshot;
}
