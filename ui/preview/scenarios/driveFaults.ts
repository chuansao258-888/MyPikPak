import type {
  DriveEntry,
  DriveEntryDetail,
  DriveListInput,
  DriveListOutput,
  DrivePort,
  FolderDisplayMode,
} from "../../src/features/files";
import type { driveFixtures } from "../fixtures/drive";
import type { PreviewPortsOptions } from "./ports";

type DriveFacetInput = Parameters<NonNullable<DrivePort["listFacet"]>>[0];
type DriveFixtureRecords = typeof driveFixtures;

export interface DriveFaultState {
  rootFailedOnce: boolean;
  appendFailedOnce: boolean;
  facetInitialFailedOnce: boolean;
  facetAppendFailedOnce: boolean;
  errorDirFailedOnce: boolean;
  detailFailedOnce: boolean;
  evictedOnce: boolean;
  newDirectoryFailed: boolean;
}

export function createDriveFaultState(): DriveFaultState {
  return {
    rootFailedOnce: false,
    appendFailedOnce: false,
    facetInitialFailedOnce: false,
    facetAppendFailedOnce: false,
    errorDirFailedOnce: false,
    detailFailedOnce: false,
    evictedOnce: false,
    newDirectoryFailed: false,
  };
}

const LONG_FOLDER_NAME =
  "这是一个用于验证单行省略号和完整标题提示的超长文件夹名称并且继续延伸以确保页面标题也会按可用宽度正确截断";
const DISPLAY_MODE_STORAGE_PREFIX = "mypikpak:preview:displayModes:";

function appendErrorAnswer(appendError: PreviewPortsOptions["appendError"]): DriveListOutput {
  if (appendError === "decode") {
    return { invalid: true } as unknown as DriveListOutput;
  }
  if (appendError === "session_changed") {
    throw { code: "session_changed", messageKey: "session.changed", retry: "none" };
  }
  throw { code: "network_failed", messageKey: "drive.append_failed", retry: "manual" };
}

export function folderFaultAnswer(
  options: PreviewPortsOptions,
  state: DriveFaultState,
  input: DriveListInput,
): DriveListOutput | undefined {
  if (window.previewBreakNextRead && input.parentId === null) {
    window.previewBreakNextRead = false;
    return { invalid: true } as unknown as DriveListOutput;
  }
  if (options.scenario === "root-fail-once" && input.parentId === null && !input.cursor && !state.rootFailedOnce) {
    state.rootFailedOnce = true;
    throw { code: "network_failed", messageKey: "drive.load_failed", retry: "manual" };
  }
  if (options.scenario === "append-fail-once" && input.parentId === null && input.cursor != null && !state.appendFailedOnce) {
    state.appendFailedOnce = true;
    return appendErrorAnswer(options.appendError);
  }
  if (input.parentId === "fixture-folder-error" && !state.errorDirFailedOnce) {
    state.errorDirFailedOnce = true;
    throw { code: "network_failed", messageKey: "drive.load_failed", retry: "manual" };
  }
  if (options.scenario === "pagination-evicted" && input.cursor && !state.evictedOnce) {
    state.evictedOnce = true;
    throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
  }
  if (options.scenario === "m4-create-load-fail" && input.parentId?.startsWith("preview-new-") && !state.newDirectoryFailed) {
    state.newDirectoryFailed = true;
    throw { code: "network_failed", messageKey: "drive.load_failed", retry: "manual" };
  }
  if (options.scenario === "large-folder" && input.parentId === null) {
    const categories = ["folder", "video", "image", "doc", "audio", "archive", "other"] as const;
    const items: DriveEntry[] = Array.from({ length: 1000 }, (_, index) => {
      const category = categories[index % categories.length]!;
      const isFolder = category === "folder";
      return {
        id: `large-item-${index}`,
        name: index === 0
          ? LONG_FOLDER_NAME
          : `${isFolder ? "合成目录" : "合成文件"}-${String(index + 1).padStart(4, "0")}${isFolder ? "" : ".mp4"}`,
        kind: isFolder ? "folder" : "file",
        category,
        sizeBytes: isFolder ? null : 1024 * 1024 * ((index % 50) + 1),
        modifiedAt: "2026-11-22T18:12:00+08:00",
        starred: index % 17 === 0,
      };
    });
    return { items, nextCursor: null };
  }
  if (options.scenario === "large-folder" && /^large-item-\d+$/.test(input.parentId ?? "")) {
    return {
      items: Array.from({ length: 24 }, (_, index) => ({
        id: `large-child-${index}`,
        name: `子目录文件-${String(index + 1).padStart(2, "0")}.txt`,
        kind: "file" as const,
        category: "doc" as const,
        sizeBytes: 1024 * (index + 1),
        modifiedAt: "2026-11-22T18:12:00+08:00",
        starred: false,
      })),
      nextCursor: null,
    };
  }
  return undefined;
}

export function detailFaultAnswer(
  options: PreviewPortsOptions,
  state: DriveFaultState,
  entryId: string,
): DriveEntryDetail | undefined {
  const largeFolderMatch = /^large-item-(\d+)$/.exec(entryId);
  if (options.scenario === "large-folder" && largeFolderMatch && Number(largeFolderMatch[1]) % 7 === 0) {
    const folderIndex = Number(largeFolderMatch[1]);
    const name = folderIndex === 0 ? LONG_FOLDER_NAME : `合成目录-${String(folderIndex + 1).padStart(4, "0")}`;
    return {
      id: entryId,
      name,
      kind: "folder",
      category: "folder",
      sizeBytes: null,
      modifiedAt: "2026-11-22T18:12:00+08:00",
      starred: true,
      locationPath: [{ id: null, name: "全部文件" }],
      createdAt: null,
      folderStats: { folderCount: 0, fileCount: 24, totalSizeBytes: 0, partial: false },
      addSource: null,
      sourceLink: null,
    };
  }
  if (options.scenario === "details-fail-once" && !state.detailFailedOnce) {
    state.detailFailedOnce = true;
    throw { code: "network_failed", messageKey: "drive.details_failed", retry: "manual" };
  }
  return undefined;
}

export function facetFaultAnswer(
  options: PreviewPortsOptions,
  state: DriveFaultState,
  input: DriveFacetInput,
  records: DriveFixtureRecords,
  account: string,
): DriveListOutput | undefined {
  if (options.facetFail === "initial" && !input.cursor && !state.facetInitialFailedOnce) {
    state.facetInitialFailedOnce = true;
    throw { code: "network_failed", messageKey: "drive.load_failed", retry: "manual" };
  }
  if (options.facetFail === "append" && input.cursor != null && !state.facetAppendFailedOnce) {
    state.facetAppendFailedOnce = true;
    return appendErrorAnswer(options.appendError);
  }
  if (options.facetPaging !== "contract") {
    return undefined;
  }
  if (input.facet === "starred") {
    const rows = records.filter((record) => record.account === account && record.entry.starred);
    const items = rows.map((record) => ({ ...record.entry }));
    options.driveTest?.facets?.push({ facet: input.facet, cursor: input.cursor ?? null, itemCount: items.length });
    return { items, nextCursor: null };
  }
  const total = 650;
  const start = input.cursor ? Number(input.cursor) : 0;
  const pageLimit = start === 0 ? 100 : 500;
  const end = Math.min(total, start + pageLimit);
  const items: DriveEntry[] = Array.from({ length: Math.max(0, end - start) }, (_, idx) => {
    const n = start + idx;
    return {
      id: `recent-contract-${n}`,
      name: `最近文件-${String(n + 1).padStart(4, "0")}.jpg`,
      kind: "file",
      category: "image",
      sizeBytes: 1024 * (n + 1),
      modifiedAt: "2026-11-22T18:12:00+08:00",
      starred: false,
    };
  });
  const nextCursor = end < total ? String(end) : null;
  options.driveTest?.facets?.push({ facet: input.facet, cursor: input.cursor ?? null, itemCount: items.length });
  return { items, nextCursor };
}

export function loadPersistedDisplayModes(key: string): FolderDisplayMode[] | undefined {
  if (typeof window === "undefined") {
    return undefined;
  }
  const raw = window.sessionStorage.getItem(`${DISPLAY_MODE_STORAGE_PREFIX}${key}`);
  if (!raw) {
    return undefined;
  }
  try {
    return JSON.parse(raw) as FolderDisplayMode[];
  } catch {
    return undefined;
  }
}

export function savePersistedDisplayModes(key: string, rows: FolderDisplayMode[]): void {
  if (typeof window === "undefined") {
    return;
  }
  window.sessionStorage.setItem(`${DISPLAY_MODE_STORAGE_PREFIX}${key}`, JSON.stringify(rows));
}
