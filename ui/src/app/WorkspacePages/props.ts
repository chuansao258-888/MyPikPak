import type { IconName } from "../../components";
import { type ArchivePort } from "../../features/archive";
import { type CloudPort } from "../../features/cloud-downloads";
import { type DriveDisplayModesController, type DriveEntry, type DrivePort, type DrivePortError, type TrashUndoResult } from "../../features/files";
import type { HistoryEntry, HistoryPort } from "../../features/history";
import { type SharePort } from "../../features/shares";
import type { OpenedArchive } from "../../domain/drive";
import type { PlaybackOrder } from "../../domain/playback";
import type { NamesTakenLookup } from "../../domain/namesTaken";
import { type TransferPort, type UploadFolderJobsPort } from "../../features/transfers";
import type { TrashPort } from "../../features/trash";
import { type DropPort, type UploadPort } from "../../features/uploads";
import type { useCloudFeed } from "../hooks/useCloudFeed";
import type { useFilesNavigationRequest } from "../hooks/useFilesNavigationRequest";
import type { useTransferHub } from "../hooks/useTransferHub";
import type { useFolderFilesView } from "../hooks/useFolderFilesView";
import type { TransferSegmentControl } from "../hooks/useTransferSegment";
import type { useUploadFlow } from "../hooks/useUploadFlow";
import type { AppRoute } from "../routes";
import type { CollectionsPort } from "../../domain/collections";
import type { LibraryPort } from "../../domain/library";
import type { CollectionWorksPort } from "../../domain/collectionWorks";
import type { BatchRenameController, BatchRenameOpenRequest } from "../../domain/batchRename";
import type { DuplicateScope, DuplicatesPort } from "../../domain/duplicates";
import type { useCollectionMemberships } from "../hooks/useCollectionMemberships";
import type { useCollectionQuickAdd } from "../hooks/useCollectionQuickAdd";

export interface WorkspacePagesProps {
  collectionsPort?: CollectionsPort;
  libraryPort?: LibraryPort;
  /** FE-P2-03: the single App-owned membership/quick-add state shared with search. */
  collectionMemberships: ReturnType<typeof useCollectionMemberships>;
  collectionQuickAdd: ReturnType<typeof useCollectionQuickAdd>;
  collectionWorksPort?: CollectionWorksPort;
  duplicatesPort?: DuplicatesPort;
  duplicatesScope: DuplicateScope | null;
  duplicatesOpenToken?: number;
  onOpenDuplicates: (scope: DuplicateScope) => void;
  onBackDuplicates: () => void;
  /** COL-R09: the App-owned shared collections picker (single dialog owner). */
  openCollectionPicker?: (entryIds: string[]) => void;
  localPins?: ReturnType<typeof import("../../features/files").useLocalPins>;
  activePage: AppRoute;
  sessionId: string;
  isRestoring?: boolean;
  now?: () => Date;
  drivePort: DrivePort;
  /** NAM-2/NAM-3: exact-name lookup for the Files name dialog inline hint. */
  namesTaken?: NamesTakenLookup;
  searchDrive?: (input: { keyword: string; cursor?: string | null; expectedSessionId: string }) => Promise<{ items: Array<{ id: string; name: string; kind: "folder" | "file"; category: DriveEntry["category"]; sizeBytes: number | null; modifiedAt: string | null; starred: boolean; parentId: string | null; locationLabel?: string }>; nextCursor: string | null }>;
  canListDrive: boolean;
  transferPort?: TransferPort;
  folderJobsPort?: UploadFolderJobsPort;
  canDownload: boolean;
  canUpload: boolean;
  uploadPort?: UploadPort;
  dropPort?: DropPort;
  trashPort?: TrashPort;
  canListTrash: boolean;
  sharePort?: SharePort;
  cloudPort?: CloudPort;
  canCreateCloud: boolean;
  canListCloud: boolean;
  canReconcileCloud: boolean;
  canRemoveCloud: boolean;
  tarNameManagedByServer: boolean;
  archivePort?: ArchivePort;
  canExtractArchive: boolean;
  historyPort?: HistoryPort;
  historyReloadToken?: number;
  onPlayHistoryEntry?: (entry: HistoryEntry) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }, autoResume?: boolean, order?: PlaybackOrder) => void;
  /** COL-R10-02: shared open path (media → player, folder → Files, other file → its location). */
  onOpenCollectionEntry?: (entry: DriveEntry) => void;
  onRevealCollectionEntry?: (entry: DriveEntry) => void;
  /** R-LIB2: the 影库 work page reuses the collection reveal / download / add path. */
  onRevealWorkFolder?: (folderId: string) => void;
  onDownloadWork?: (entries: DriveEntry[]) => void;
  onAddWorkToCollection?: (folderId: string) => void;
  accountLabel?: string;
  hostActionRequest?: { token: number; action: string; entry: DriveEntry } | null;
  onHostActionConsumed?: () => void;
  compactToolbar: HTMLDivElement | null;
  toolbarActionsHost: HTMLDivElement | null;
  contentRevision: number;
  trashRevision: number;
  canUndoTrash: boolean;
  /** BRW-B18a: a completed trash restore; every listing handles it with one silent revalidation. */
  trashRestore: { key: number; restoredIds: string[] } | null;
  archiveRequest: OpenedArchive | null;
  transfers: ReturnType<typeof useTransferHub>;
  folderFilesView?: ReturnType<typeof useFolderFilesView>;
  /** SCT-1: which segment of 传输 shows, and with which filter. */
  transferSegment: TransferSegmentControl;
  cloud: ReturnType<typeof useCloudFeed>;
  upload: ReturnType<typeof useUploadFlow>;
  filesNav: ReturnType<typeof useFilesNavigationRequest>;
  displayModes?: DriveDisplayModesController;
  /** R59-E N2 / BRW-B17: set while the folder view was opened from the cached search results. */
  backToSearch?: { originFolderId: string | null; onBack: () => void; onClear: () => void };
  onActivePageChange: (page: AppRoute) => void;
  /** FE-NAV-03: reports the folder the Files view is showing so uploads target it. */
  onCurrentFolderChange?: (folderId: string | null) => void;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onContentRevision: () => void;
  onPublishFeedback: (
    message: string,
    icon?: IconName,
    action?: { label: string; onClick: () => void },
    onDone?: () => void,
  ) => void;
  onShare: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onSetWallpaper?: (entryId: string) => void;
  onTrashSucceeded: (entryIds: string[], options: { toast: boolean }) => void;
  onUndoTrash: () => Promise<TrashUndoResult>;
  onOpenArchive: (entry: OpenedArchive) => void;
  onCloseArchive: () => void;
  /** BRN-01/BRN-06: App-owned batch rename executor plus its source entry callback. */
  batchRename: BatchRenameController;
  onBatchRename: (request: BatchRenameOpenRequest) => void;
}

export interface WorkspacePagesContentState {
  props: WorkspacePagesProps;
  prefetchedSnapshots: import("../hooks/usePagePrefetch").PrefetchedPageSnapshots;
  collectionMemberships: ReturnType<typeof import("../hooks/useCollectionMemberships").useCollectionMemberships>;
  collectionQuickAdd: ReturnType<typeof import("../hooks/useCollectionQuickAdd").useCollectionQuickAdd>;
  inFilesGroup: boolean;
  isSharesActive: boolean;
  isHistoryActive: boolean;
  isTrashActive: boolean;
  mountShares: boolean;
  mountHistory: boolean;
  mountTrash: boolean;
  batchSucceeded: number;
  batchFailed: number;
}
