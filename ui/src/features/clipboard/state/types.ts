import type { ClipboardShareHit } from "../../../domain/clipboard";

export type { ClipboardShareHit };

export interface ClipboardPort {
  readShare(input: { expectedSessionId: string }): Promise<ClipboardShareHit | null>;
}
