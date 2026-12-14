import type { ClipboardMagnetHit, ClipboardShareHit } from "../../../domain/clipboard";

export type { ClipboardMagnetHit, ClipboardShareHit };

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
