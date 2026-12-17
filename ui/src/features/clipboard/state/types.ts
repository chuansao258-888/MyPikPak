import type { ClipboardMagnetHit, ClipboardShareHit } from "../../../domain/clipboard";
import type { CloudAdmissionItem } from "../../../domain/cloud";
import type { LinkPreviewPort } from "../hooks/useLinkPreview";

export type { ClipboardMagnetHit, ClipboardShareHit };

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
  readShare(input: { expectedSessionId: string }): Promise<ClipboardShareHit | null>;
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
}
