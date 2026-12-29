import type { CollectionEntry, CollectionViewMode, RecentCollection } from "../../../../components";
import type { BatchItemResult, DriveEntry, DrivePort, DrivePortError, DriveSortDirection, DriveSortField, TrashUndoResult } from "../../../files";
import type { BatchRenameOpenRequest } from "../../../../domain/batchRename";
import type { SearchFilter, SearchHit, SearchIndexStatus, SearchPort } from "../../state/types";

export interface SearchResultsPageProps {
  sessionId: string;
  port: SearchPort;
  drivePort: DrivePort;
  query: { keyword: string; filter: SearchFilter | null; token: number };
  indexStatus: SearchIndexStatus | null;
  onRebuild(): void;
  onCancelRebuild(): void;
  onFilterChange(filter: SearchFilter | null): void;
  onOpenFolder(hit: SearchHit): void;
  onOpenLocation?: (hit: SearchHit) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  onDownload?: (entries: DriveEntry[]) => void;
  onSetWallpaper?: (entryId: string) => void;
  /** R59-E: shared Files selection actions on the search hits. */
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  /** COL-R09: App-owned collections picker, opened with the menu-scoped entry ids. */
  onAddToCollections?: (entryIds: string[]) => void;
  recentCollections?: RecentCollection[];
  onQuickAddToCollection?: (entryIds: string[], collectionId: string) => void;
  collectionMemberships?: ReadonlyMap<string, { count: number; tooltip: string }>;
  onVisibleCollectionEntriesChange?: (entries: readonly CollectionEntry[]) => void;
  moveToTrash?: (input: { entryIds: string[]; expectedSessionId: string; requestId: string }) => Promise<BatchItemResult[]>;
  onTrashSucceeded?: (entryIds: string[], options: { toast: boolean }) => void;
  onUndoTrash?: () => Promise<TrashUndoResult>;
  canUndoTrash?: boolean;
  reconcileTrashMutation?: DrivePort["reconcileMutation"];
  onPublishFeedback?: (
    message: string,
    icon?: "check" | "alert",
    action?: { label: string; onClick: () => void },
  ) => void;
  onContentRevision?: () => void;
  onOpenFolderById?: (folderId: string | null) => void;
  /** KBD-4: Backspace and Alt+← leave the results. */
  onBack?: () => void;
  /** False while a folder opened from the results is on screen (R59-E N2 keep-alive). */
  active: boolean;
  sort?: { sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean };
  onChangeSort?: (patch: Partial<{ sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean }>) => void;
  viewMode?: CollectionViewMode;
  onChannelViewMode?(mode: CollectionViewMode): void;
  now?: () => Date;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  /** BRN-01/BRN-08: App-owned batch rename entry over the selected hits. */
  onBatchRename?: (request: BatchRenameOpenRequest) => void;
  /** CONS-R11 (SEL-A04): the App-owned pin controller shared with FilesPage (content.tsx:101). */
  localPins?: ReturnType<typeof import("../../../files").useLocalPins>;
}
