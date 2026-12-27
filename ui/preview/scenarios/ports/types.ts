import type { DriveListInput } from "../../../src/features/files";
import type { PreviewAccountMode } from "../account";
import type { PreviewSettingsMode } from "../settings";
import type { PreviewSearchPhase } from "../search";
import type { PreviewSwitches } from "../switches";

export type PreviewScenarioId =
  | "normal"
  | "long-title"
  | "pagination"
  | "auth-slow"
  | "auth-launch-fail"
  | "auth-storage-fail"
  | "lgn-password-ok"
  | "lgn-password-denied"
  | "lgn-phone-ok"
  | "lgn-phone-wrong-code"
  | "lgn-phone-unregistered"
  | "lgn-qr-success"
  | "lgn-qr-expired"
  | "lgn-qr-denied"
  | "lgn-qr-scanned"
  | "root-fail-once"
  | "append-fail-once"
  | "slow-travel-race"
  | "details-fail-once"
  | "pagination-evicted"
  | "transfer-fail-once"
  | "transfer-capability-off"
  | "transfer-enqueue-fail"
  | "transfer-dest-unavailable"
  | "transfer-pick-cancel"
  | "transfer-missing-file"
  | "transfer-delete-fail"
  | "transfer-mixed"
  | "ui-active-transfers"
  | "m4-writes"
  | "m4-scope-change"
  | "m4-create-load-fail"
  | "m5a-uploads"
  | "m5a-upload-recovery"
  | "m5b"
  | "m5c-tar"
  | "large-folder"
  | "m7a"
  | "m7b"
  | "brn"
  | "quota-normal"
  | "quota-near-full"
  | "viewer-image-ok"
  | "viewer-load-fail"
  | "viewer-single"
  | "viewer-portrait"
  | "viewer-boundary"
  | "viewer-preview-unsupported"
  | "viewer-text-ok"
  | "viewer-text-truncated"
  | "history-list"
  | "history-grid"
  | "history-empty"
  | "history-error"
  | "drive-events"
  | "col-r10"
  | "col3-cinema"
  | "library"
  | "showcase"
  | "duplicates";

export interface PreviewPortsOptions extends PreviewSwitches {
  scenario: PreviewScenarioId;
  baseDelayMs?: number;
  /** FX-BUG-1: separate cached facet paint from its network refresh. */
  facetListDelayMs?: number;
  facetSnapshotImmediate?: boolean;
  geometry?: boolean;
  searchPhase?: PreviewSearchPhase;
  settingsMode?: PreviewSettingsMode;
  accountMode?: PreviewAccountMode;
  webManagement?: boolean;
  activeTransfers?: boolean;
  /** BUB-2a: extra active cloud rows so the bubble list overflows. */
  bubbleRows?: number;
  appendError?: "network" | "decode" | "session_changed";
  facetFail?: "initial" | "append";
  facetPaging?: "contract";
  persistDisplayModes?: boolean;
  /** COL-3 preview harness: seed >1000 works for the poster-wall virtualization run. */
  cinemaLarge?: boolean;
  /** BRW-B13 preview harness: hold write receipts so tests can observe optimistic UI. */
  writeDelayMs?: number;
  /** R63-3 preview harness: hold the search query so the search loading state can be observed. */
  searchDelayMs?: number;
  /** BRW-B16 preview harness: seed a low-position folder with children into both facets, scrolled lists included. */
  facetDrill?: boolean;
  /** BRW-B18 preview harness: seed a root folder with this many file children so it paginates and scrolls. */
  restoreRows?: number;
  writeFailure?: "trash" | "rename" | "star" | "create";
  /** CLIP-1 preview harness: "share" seeds a synthetic clipboard share hit. */
  clipboardShare?: string;
  /** CLIP-2/MAG-1 preview harness: "magnet" seeds a clipboard magnet hit, "pending" an external one. */
  clipboardMagnet?: string;
  /** CLD-PV e2e: "", "cover", "off", "limited", "error", "nocover" or "long" preview fixture. */
  linkPreview?: string;
  /** LNK screenshots: the next `cloud_create_tasks` grant line fails. */
  clipCreateFail?: boolean;
  /** LC-5: "server" is the release behaviour (no name field, the server names the archive). */
  tarName?: string;
  driveTest?: {
    beforeList: (input: DriveListInput) => Promise<void>;
    gets: { entryId: string; localOnly: boolean }[];
    facets?: { facet: string; cursor: string | null; itemCount: number }[];
    thumbnailCalls?: { entryId: string; modifiedAt?: string | null; size?: "large" }[];
    /** COL-3g: originals requested through collection_work_cover_image per work-page open. */
    coverImageCalls?: { entryId: string; modifiedAt?: string | null }[];
    /** COL-3: pages the cinema reconcile crawler requested (cursor + item count). */
    cinemaRemotePages?: { parentId: string; cursor: string | number | null; itemCount: number }[];
  };
  /** Lc15 r5 screenshots: synthetic uploads stay active (running) instead of completing at once. */
  uploadPending?: boolean;
  /** LUP-U3 preview states: seed folder jobs / large drop dialog for visual & e2e checks. */
  lupState?: "confirm" | "running" | "slowed" | "offline" | "full" | "failures" | "done" | "scale" | "scale-failures" | "mixed";
  /** STU-B04 preview harness: serve a persisted first page, then delay/fail the refresh. */
  netSnapshots?: boolean;
  netSnapshotFail?: boolean;
  netSnapshotDelayMs?: number;
}

