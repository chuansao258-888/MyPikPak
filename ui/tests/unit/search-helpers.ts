import { vi } from "vitest";
import type {
  SearchCoverage,
  SearchFilter,
  SearchHit,
  SearchIndexStatus,
  SearchPort,
} from "../../src/features/search";

export const hit = (id: string, name: string, overrides: Partial<SearchHit> = {}): SearchHit => ({
  id, name, kind: "file" as const, category: "video" as const, sizeBytes: 10,
  modifiedAt: "2026-11-22T10:00:00.000Z", starred: false, parentId: "p1",
  locationLabel: "全部文件 / 旅行照片", matchedRanges: [], ...overrides,
} as SearchHit);

export function port(overrides: Partial<SearchPort> = {}): SearchPort {
  return {
    query: vi.fn(async () => ({ items: [], nextCursor: null, coverage: { source: "local" as const, completeness: "complete" as const, reason: null } })),
    historyList: vi.fn(async () => []),
    historyRemove: vi.fn(async () => []),
    historyClear: vi.fn(async () => []),
    indexStatus: vi.fn(async () => ({
      phase: "active" as const, generation: 1, coverage: { source: "local" as const, completeness: "complete" as const, reason: null },
      scannedDirectories: 3, indexedEntries: 9,
      supportedFilters: ["starred", "audio", "image", "video", "folder", "shared", "uploaded"] as SearchFilter[],
      lastError: null,
    })),
    rebuild: vi.fn(async () => ({
      phase: "building" as const, generation: 2, coverage: { source: "none" as const, completeness: "none" as const, reason: null },
      scannedDirectories: 0, indexedEntries: 0, supportedFilters: [], lastError: null,
    })),
    cancelRebuild: vi.fn(async () => ({
      phase: "failed" as const, generation: 2, coverage: { source: "none" as const, completeness: "none" as const, reason: null },
      scannedDirectories: 0, indexedEntries: 0, supportedFilters: [], lastError: "cancelled",
    })),
    ...overrides,
  };
}

export const hitsPort = () => port({
  query: vi.fn(async () => ({
    items: [hit("v1", "海边日记.mp4"), hit("i1", "海岸日出.jpg", { category: "image" }),
      hit("f1", "相册文件夹", { kind: "folder", category: "folder", sizeBytes: null })],
    nextCursor: null, coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
  })) as SearchPort["query"],
});

export const readyStatus = (supportedFilters: SearchFilter[] = []) => ({
  phase: "active" as const, generation: 1, coverage: { source: "local" as const, completeness: "complete" as const, reason: null },
  scannedDirectories: 3, indexedEntries: 9, supportedFilters, lastError: null,
}) satisfies SearchIndexStatus;
