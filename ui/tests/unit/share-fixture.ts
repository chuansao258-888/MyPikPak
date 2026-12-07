import { vi } from "vitest";
import type { DriveEntry } from "../../src/features/files";
import type { SharePort, ShareRecord } from "../../src/features/shares/state/types";

export const record: ShareRecord = {
  id: "share-a", name: "测试文件.mp4", status: "active", expirationDisplayLabel: "永久有效",
  createdAt: "2026-11-23T00:00:00Z", modifiedAt: null, sizeBytes: 1024,
  viewCount: null, saveCount: null, followerCount: null, fileCount: 1, entryKind: "file",
};

export const file: DriveEntry = {
  id: "file-a", name: record.name, kind: "file", category: "video", sizeBytes: 1024, modifiedAt: null, starred: false,
};
export const detail = { record, shareUrl: "https://example.invalid/DEMO-test", passcode: null };
export const now = () => new Date(2026, 10, 23, 12);
export function sharePort(overrides: Partial<SharePort> = {}): SharePort {
  return { copyLink: vi.fn().mockResolvedValue({ copied: true }),
    reconcile: vi.fn().mockResolvedValue({ status: "unresolved", results: [] }), ...overrides };
}
