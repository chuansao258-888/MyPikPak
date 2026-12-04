import type { BreadcrumbItem } from "../components";
import { canOpenMediaEntry, type DriveEntryDetail } from "../features/files";

export interface DriveEntryOpenTarget {
  id: string;
  kind: "folder" | "file";
  category: string;
}

export interface OpenDriveEntryDeps {
  sessionId: string | null;
  getEntry?: (input: { entryId: string; expectedSessionId: string }) => Promise<DriveEntryDetail>;
  activeSessionIdRef: { current: string | null };
  canPlayMedia: boolean;
  openMediaEntry: (entryId: string, autoResume: boolean, category: string) => void;
  setFilesNavigate: (request: { token: number; path: BreadcrumbItem[]; selectEntryId?: string }) => void;
  clearFilesSearchOrigin: () => void;
  openFilesPage: () => void;
}

/** COL-R10-02: one open path for pinned and collection entries — media plays,
 * folders navigate into themselves, other files navigate to their location and get selected. */
export function openDriveEntry(
  deps: OpenDriveEntryDeps,
  target: DriveEntryOpenTarget,
  onFailed?: (code: string | undefined) => void,
  revealFromSearch?: (folderId: string | null) => void,
): void {
  const { sessionId, getEntry, activeSessionIdRef } = deps;
  if (!sessionId || !getEntry) return;
  void getEntry({ entryId: target.id, expectedSessionId: sessionId }).then((detail) => {
    if (activeSessionIdRef.current !== sessionId) return;
    if (!revealFromSearch && canOpenMediaEntry({ kind: target.kind, category: target.category, name: detail.name }, deps.canPlayMedia)) {
      deps.openMediaEntry(target.id, false, target.category);
      return;
    }
    const path = !revealFromSearch && target.kind === "folder"
      ? [...detail.locationPath, { id: target.id, name: detail.name }]
      : detail.locationPath;
    deps.setFilesNavigate({ token: Date.now(), path, ...(revealFromSearch || target.kind === "file" ? { selectEntryId: target.id } : null) });
    if (revealFromSearch) revealFromSearch(path.at(-1)?.id ?? null);
    else deps.clearFilesSearchOrigin();
    deps.openFilesPage();
  }, (error: { code?: string }) => {
    if (activeSessionIdRef.current !== sessionId) return;
    onFailed?.(error?.code);
  });
}
