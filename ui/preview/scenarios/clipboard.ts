import type { ClipboardShareHit } from "../../src/domain/clipboard";
import type { ClipboardPort } from "../../src/features/clipboard";

/** CLIP-1 e2e fixture: synthetic share hit (example hosts only, SEC-01). */
export const CLIP1_PREVIEW_SHARE_HIT: ClipboardShareHit = {
  url: "https://mypikpak.com/s/CLIP1DEMO0000000000A",
  passcode: "k7f2",
};

export function createSyntheticClipboardPort(hit: ClipboardShareHit | null): ClipboardPort {
  return {
    async readShare() {
      return hit;
    },
  };
}
