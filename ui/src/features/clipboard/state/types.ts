import type { ClipboardMagnetHit, ClipboardShareHit } from "../../../domain/clipboard";

export type { ClipboardMagnetHit, ClipboardShareHit };

export interface ClipboardPort {
  readShare(input: { expectedSessionId: string }): Promise<ClipboardShareHit | null>;
  /** CLIP-2b: focus-triggered magnet detection over the clipboard text. */
  detectMagnet(input: { expectedSessionId: string }): Promise<ClipboardMagnetHit | null>;
  /** MAG-1c: pop one magnet handed over by the OS (`magnet:` protocol). */
  takePendingMagnet(input: { expectedSessionId: string }): Promise<ClipboardMagnetHit | null>;
  /** MAG-1c: warm-start handoff notification; returns the unsubscribe. */
  subscribeExternalMagnet(onReceived: () => void): () => void;
}
