import {
  PACK_FROM_SHARED_NAME,
  type ClipPopupShare,
  type ClipboardMagnetHit,
} from "../../src/domain/clipboard";
import type { ClipShareCardPort, ClipboardPort } from "../../src/features/clipboard";

/** CLIP-1 / LC-115 e2e fixture: synthetic share grant reference (no raw code or passcode). */
export const CLIP1_PREVIEW_SHARE_HIT: ClipPopupShare = {
  grantId: "preview-clip1-share-grant",
  hasPasscode: false,
};

/** CLIP-2c e2e fixture: synthetic magnet hit (grant id only, no real URI). */
export const CLIP2_PREVIEW_MAGNET_HIT: ClipboardMagnetHit = {
  kind: "magnet",
  grantId: "preview-clip2-magnet-grant",
  fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
  displayName: "演示磁力链接",
};

/** CLD-LINK-1d fixture: synthetic ed2k hit (decoded file name, grant id only). */
export const CLD_LINK_PREVIEW_ED2K_HIT: ClipboardMagnetHit = {
  kind: "ed2k",
  grantId: "preview-cld-link-ed2k-grant",
  fingerprint: "c3d4e5f6a7b8c9d0",
  displayName: "演示电驴文件.mp4 · 1.0 GB",
};

/** MAG-1c e2e fixture: a magnet handed over before the window was ready. */
export const MAG1_PREVIEW_PENDING_HIT: ClipboardMagnetHit = {
  kind: "magnet",
  grantId: "preview-mag1-pending-grant",
  fingerprint: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
  displayName: "演示外部磁力链接",
};

/** LNK-3 fixture: an 80-character name so the card checks overflow. */
export const CLIP2_PREVIEW_LONG_HIT: ClipboardMagnetHit = {
  kind: "magnet",
  grantId: "preview-clip2-long-grant",
  fingerprint: "c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2",
  displayName: "ABW-118 演示合集 超长标题用于检查卡片内的换行与截断是否保持在边缘内不会溢出到窗口之外 这是一个八十字符左右的名称",
};

export interface PreviewClipboardFixture {
  share?: ClipPopupShare | null;
  magnet?: ClipboardMagnetHit | null;
  pending?: ClipboardMagnetHit[];
}

export const SHARE_PREVIEW_KINDS = new Set([
  "share",
  "share-pass",
  "share-saved",
  "share-gone",
  "share-error",
  "share-partial",
  "share-unknown",
  "share-held",
  "share-space-full",
]);

export function createSyntheticClipSharePort(kind = "share"): ClipShareCardPort {
  return {
    async openShare() {
      await new Promise((resolve) => setTimeout(resolve, 120));
      if (kind === "share-pass") return { status: "passcode_required" };
      if (kind === "share-gone") return { status: "unavailable", reason: "expired" };
      if (kind === "share-error") {
        throw { code: "network_failed", messageKey: "share.resolve_failed", retry: "manual" };
      }
      return { status: "ok", title: "夏日旅行", itemCount: 128, sizeBytes: 2_469_606_195 };
    },
    async saveShare(input) {
      if (kind === "share-held") {
        await new Promise((resolve) => setTimeout(resolve, 900));
      } else {
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
      if (kind === "share-pass" && input.passcode !== "k7f2") {
        throw { code: "passcode_invalid", messageKey: "share.passcode_invalid", retry: "manual" };
      }
      if (kind === "share-space-full") {
        throw { code: "drive_space_full", messageKey: "drive.space_full", retry: "manual" };
      }
      if (kind === "share-unknown") {
        throw { code: "outcome_unknown", messageKey: "share.mutation_unknown", retry: "reconcile" };
      }
      if (kind === "share-partial") {
        return {
          savedCount: 2,
          failedCount: 1,
          unknownCount: 0,
          firstFailureCode: "drive_space_full",
          targetPathLabel: input.stayInShared ? PACK_FROM_SHARED_NAME : "旅行视频",
          landedFolder: input.stayInShared
            ? { id: "preview-pack-shared", name: PACK_FROM_SHARED_NAME }
            : { id: input.targetFolderId, name: "旅行视频" },
          moveFailed: false,
        };
      }
      return {
        savedCount: 128,
        failedCount: 0,
        unknownCount: 0,
        firstFailureCode: null,
        targetPathLabel: input.stayInShared ? PACK_FROM_SHARED_NAME : "旅行视频",
        landedFolder: input.stayInShared
          ? { id: "preview-pack-shared", name: PACK_FROM_SHARED_NAME }
          : { id: input.targetFolderId, name: "旅行视频" },
        moveFailed: false,
      };
    },
    async viewShare() {
      return undefined;
    },
  };
}

export function createSyntheticClipboardPort(fixture: PreviewClipboardFixture): ClipboardPort {
  const pending = [...(fixture.pending ?? [])];
  return {
    async readShare() {
      return fixture.share ?? null;
    },
    subscribeShareHit(onHit) {
      if (!fixture.share) return () => undefined;
      const hit = fixture.share;
      const timer = setTimeout(() => onHit(hit), 0);
      return () => clearTimeout(timer);
    },
    async detectMagnet() {
      return fixture.magnet ?? null;
    },
    async takePendingMagnet() {
      return pending.shift() ?? null;
    },
    subscribeExternalMagnet() {
      // The preview host has no single-instance handoff; tests drive the hook
      // directly (ui/tests/unit/external-magnet-handoff.test.tsx).
      return () => undefined;
    },
    subscribeLinkHit(onHit) {
      // R-CLD1: the trigger is the Rust detector's event, not window focus. The
      // preview host has no native listener, so it replays the fixture once on
      // subscribe, standing in for `clipboard://link-hit`.
      if (!fixture.magnet) return () => undefined;
      const hit = fixture.magnet;
      const timer = setTimeout(() => onHit(hit), 0);
      return () => clearTimeout(timer);
    },
  };
}
