import type { BreadcrumbItem } from "../components";
import { canOpenMediaEntry, type DriveEntryDetail } from "../features/files";
import { parsePortError } from "../domain/portError";

const UNKNOWN_PORT_ERROR = { code: "unknown", messageKey: "error.unexpected" };

function isDriveNotFound(error: unknown): boolean {
  const failure = parsePortError(error, UNKNOWN_PORT_ERROR).code;
  return failure === "drive_not_found" || failure === "DriveNotFound";
}

export interface DriveEntryOpenTarget {
  id: string;
  kind: "folder" | "file";
  category: string;
}

export interface OpenDriveEntryDeps {
  sessionId: string | null;
  getEntry?: (input: { entryId: string; expectedSessionId: string; localOnly?: boolean }) => Promise<DriveEntryDetail>;
  activeSessionIdRef: { current: string | null };
  canPlayMedia: boolean;
  openMediaEntry: (entryId: string, autoResume: boolean, category: string) => void;
  setFilesNavigate: (request: { token: number; path: BreadcrumbItem[]; selectEntryId?: string }) => void;
  clearFilesSearchOrigin: () => void;
  openFilesPage: () => void;
  /** FE-NAV-07: latest open wins; stale `getEntry` answers are ignored. */
  navSeqRef: { current: number };
}

/** COL-R10-02: one open path for pinned and collection entries — media plays,
 * folders navigate into themselves, other files navigate to their location and get selected. */
export function openDriveEntry(
  deps: OpenDriveEntryDeps,
  target: DriveEntryOpenTarget,
  onFailed?: (code: string | undefined) => void,
  /** Reveal mode: navigate to the entry's location and select it instead of opening it.
   * A callback also keeps the search origin (search results reveal). */
  reveal: boolean | ((folderId: string | null) => void) = false,
): void {
  const { sessionId, getEntry, activeSessionIdRef, navSeqRef } = deps;
  if (!sessionId || !getEntry) return;
  const requestSeq = ++navSeqRef.current;
  const stale = () => activeSessionIdRef.current !== sessionId || navSeqRef.current !== requestSeq;
  // FB-09a: the local SQLite index answers in <= 50 ms with zero network; the
  // remote walk runs only when the entry is not in the local index.
  const local = getEntry({ entryId: target.id, expectedSessionId: sessionId, localOnly: true });
  const detail = local.catch((error: unknown) => {
    if (!isDriveNotFound(error) || stale()) throw error;
    return getEntry({ entryId: target.id, expectedSessionId: sessionId });
  });
  void detail.then((detail) => {
    if (stale()) return;
    const revealing = reveal !== false;
    if (!revealing && canOpenMediaEntry({ kind: target.kind, category: target.category, name: detail.name }, deps.canPlayMedia)) {
      deps.openMediaEntry(target.id, false, target.category);
      return;
    }
    const path = !revealing && target.kind === "folder"
      ? [...detail.locationPath, { id: target.id, name: detail.name }]
      : detail.locationPath;
    deps.setFilesNavigate({ token: Date.now(), path, ...(revealing || target.kind === "file" ? { selectEntryId: target.id } : null) });
    if (typeof reveal === "function") reveal(path.at(-1)?.id ?? null);
    else deps.clearFilesSearchOrigin();
    deps.openFilesPage();
  }, (error: { code?: string }) => {
    if (stale()) return;
    onFailed?.(error?.code);
  });
}
