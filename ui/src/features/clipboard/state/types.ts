import type { ClipPopupSaveOrder, ClipPopupShare, ClipboardMagnetHit } from "../../../domain/clipboard";
import type { CloudAdmissionItem } from "../../../domain/cloud";
import type { LinkPreviewPort } from "../hooks/useLinkPreview";

export type { ClipPopupShare, ClipboardMagnetHit };

export interface ClipboardCreateLine {
  index: number;
  kind: "magnet" | "url";
  grantId: string;
  operationId: string;
}

export interface ClipboardCreateRequest {
  expectedSessionId: string;
  requestId: string;
  targetFolderId: string | null;
  lines: ClipboardCreateLine[];
}

/** The create surface the magnet dialog and the popup window need (CLD-PV-2 adds preview). */
export interface ClipboardCreatePort extends LinkPreviewPort {
  createTasks(input: ClipboardCreateRequest): Promise<CloudAdmissionItem[]>;
}

export interface ClipboardPort {
  readShare(input: { expectedSessionId: string }): Promise<ClipPopupShare | null>;
  /** CLD-LINK-1d: focus-triggered supported cloud-link detection over clipboard text. */
  detectMagnet(input: { expectedSessionId: string }): Promise<ClipboardMagnetHit | null>;
  /** MAG-1c: pop one magnet handed over by the OS (`magnet:` protocol). */
  takePendingMagnet(input: { expectedSessionId: string }): Promise<ClipboardMagnetHit | null>;
  /** MAG-1c: warm-start handoff notification; returns the unsubscribe. */
  subscribeExternalMagnet(onReceived: () => void): () => void;
  /**
   * R-CLD1: the workspace in-page dialog is fed by the Rust detector (the
   * single clipboard detector) over an event, not by focus reads.
   */
  subscribeLinkHit?(onHit: (hit: ClipboardMagnetHit) => void): () => void;
  /** R-CLD2: summary 「在主窗口查看」 prefills the create dialog with these grants. */
  subscribeOpenCreate?(onHits: (hits: ClipboardMagnetHit[]) => void): () => void;
  /** LC-115 R1: the Rust detector hands a share hit to a focused workspace. */
  subscribeShareHit?(onHit: (hit: ClipPopupShare) => void): () => void;
  /** LC-115: popup 「查看文件」 hands the share code and passcode to the workspace. */
  subscribeOpenShare?(onOpen: (input: { shareCode: string; passcode: string | null }) => void): () => void;
  /** LC-115: popup 「查看文件夹」 opens the folder in the workspace. */
  subscribeOpenFolder?(onOpen: (input: { folderId: string | null; folderName: string }) => void): () => void;
  /** LC-124 R6: drain popup save orders queued for this session. */
  takeSaveOrders?(input: { expectedSessionId: string }): Promise<ClipPopupSaveOrder[]>;
  /** LC-124 R6: notified when a popup hands a save order to the workspace. */
  subscribeSaveOrder?(onOrder: () => void): () => void;
  /** LC-124 R7: announce a finished save for unfocused Windows notifications. */
  saveAnnounce?(input: { topic: "share_save" | "cloud_add"; done: number; failed: number }): Promise<void>;
}
