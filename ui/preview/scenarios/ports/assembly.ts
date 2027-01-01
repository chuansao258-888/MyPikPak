import type { PreviewPortsOptions } from "./types";
import type { DrivePort, FolderDisplayMode } from "../../../src/features/files";
import type { TransferPort, UploadFolderJobsPort } from "../../../src/features/transfers";
import type { DropPort, UploadPort } from "../../../src/features/uploads";
import type { SessionPort, SessionStartCallbacks } from "../../../src/features/login";
import { driveFixtures, duplicatePreviewDriveFixtures } from "../../fixtures/drive";
import { loadPersistedDisplayModes, createDriveFaultState } from "../driveFaults";
import { failFirstLaterPage, failOnDemand, holdOnDemand, wrapFirstCall } from "../switches";
import { createSyntheticSessionPort } from "./session";
import { createSyntheticDrivePort } from "./drive";
import { syntheticUploads } from "./uploads";
export type { PreviewPortsOptions, PreviewScenarioId } from "./types";

import type { CloudPort } from "../../../src/features/cloud-downloads";
import type { ArchivePort } from "../../../src/features/archive";
import { createSyntheticTransferPort } from "../transfers";
import type { TrashPort } from "../../../src/features/trash";
import { attachSyntheticWrites } from "../writes";
import { createSyntheticCloud } from "../cloud";
import { createSyntheticTar } from "../tar";
import { createSyntheticArchive } from "../archive";
import { createSyntheticSearch } from "../search";
import type { SearchPort } from "../../../src/features/search";
import { createSyntheticSettingsPort } from "../settings";
import {
  CLIP1_PREVIEW_SHARE_HIT,
  CLIP2_PREVIEW_MAGNET_HIT,
  CLIP2_PREVIEW_LONG_HIT,
  CLD_LINK_PREVIEW_ED2K_HIT,
  MAG1_PREVIEW_PENDING_HIT,
  SHARE_PREVIEW_KINDS,
  createSyntheticClipboardPort,
  createSyntheticClipSharePort,
} from "../clipboard";
import type { ClipShareCardPort, ClipboardPort } from "../../../src/features/clipboard";
import type { SettingsPort } from "../../../src/features/settings";
import { createSyntheticAccountPort, type PreviewAccountQuotaHandle } from "../account";
import type { AccountPort } from "../../../src/features/account";
import type { CollectionsPort } from "../../../src/domain/collections";
import type { CollectionWorksPort } from "../../../src/domain/collectionWorks";
import type { LibraryPort } from "../../../src/domain/library";
import { createSyntheticLibrary, LIBRARY_WORKS } from "../library";
import { createSyntheticCollections } from "../collections";
import { createSyntheticCollectionWorks, seedCinemaRecords } from "../collectionWorks";
import type { DuplicatesPort } from "../../../src/domain/duplicates";
import { createSyntheticDuplicatesPort } from "../duplicates";
import type { HistoryPort } from "../../../src/features/history";
import { createSyntheticHistoryPort } from "../history";
import { createShowcase, seedShowcaseCollections, showcaseAccount, showcaseHistory, showcaseTransfers } from "../showcase";
import {
} from "../driveFaults";

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export function createSyntheticPorts(options: PreviewPortsOptions): {
  sessionPort: SessionPort;
  drivePort: DrivePort;
  collectionsPort: CollectionsPort;
  collectionWorksPort: CollectionWorksPort;
  libraryPort?: LibraryPort;
  duplicatesPort?: DuplicatesPort;
  transferPort: TransferPort;
  folderJobsPort?: UploadFolderJobsPort;
  canDownload: boolean;
  uploadPort?: UploadPort;
  dropPort?: DropPort;
  dropTest?: NonNullable<Window["__mpTestUploadDrop"]>;
  trashPort?: TrashPort;
  cloudPort?: CloudPort;
  canCreateCloud: boolean;
  canListCloud: boolean;
  canReconcileCloud: boolean;
  canRemoveCloud: boolean;
  archivePort?: ArchivePort;
  clipboardPort?: ClipboardPort;
  clipSharePort?: ClipShareCardPort;
  canArchive: boolean;
  canExtractArchive: boolean;
  searchPort?: SearchPort;
  searchCalls?: { query: number; status: number; rebuild: number; cancel: number };
  settingsPort?: SettingsPort;
  accountPort?: AccountPort;
  historyPort?: HistoryPort;
  accountQuotaTest?: PreviewAccountQuotaHandle;
  tarNameManagedByServer: boolean;
  driveChangeTest?: {
    emitForRoot: () => void;
    emitForFolder?: (folderId: string) => void;
    changeCinemaFolder?: (folderId: string, change: { trashed?: boolean; parent?: string | null; name?: string }) => void;
    addCover?: (folderId: string, name?: string) => void;
  };
} {
  const sessionState = { attemptCounter: 0, activeTimers: new Map<string, number[]>(), authAttempts: 0, activeSessionId: null as string | null, attemptCallbacks: new Map<string, SessionStartCallbacks>(), phoneWrongCodeUsed: false };
  const faultState = createDriveFaultState();
  // Preview data is deliberately session-local. Product persistence belongs
  // to the Rust display-mode store; preview must not mutate browser storage.
  const displayModes = new Map<string, FolderDisplayMode[]>();
  const showcase = options.scenario === "showcase" ? createShowcase() : undefined;
  const records = showcase?.records ?? driveFixtures.map((row) => ({ ...row, entry: { ...row.entry } }));
  if (options.scenario === "duplicates") records.push(...duplicatePreviewDriveFixtures);
  if (options.scenario === "library") {
    const libraryRoots: [string, string][] = [["lib-root-a", "影库示例 A"], ["lib-root-b", "影库示例 B"]];
    for (const [rootId, name] of libraryRoots) {
      records.push({ account: "synthetic-a", parent: null, entry: { id: rootId, name, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: "2026-12-01T00:00:00Z", starred: false } });
    }
    for (let i = 0; i < (options.libraryWorks ?? LIBRARY_WORKS); i += 1) {
      const n = String(i + 1).padStart(2, "0"); const id = `lib-work-${n}`; const rootId = i < 20 ? "lib-root-a" : "lib-root-b";
      records.push({ account: "synthetic-a", parent: rootId, entry: { id, name: i % 7 === 0 ? `示例片段 ${n}` : `ABP-${100 + i} 示例作品 ${n}`, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: `2026-12-${String(i % 28 + 1).padStart(2, "0")}T00:00:00Z`, starred: false } });
      records.push({ account: "synthetic-a", parent: id, entry: { id: `${id}-video`, name: `ABP-${100 + i}.mp4`, kind: "file", category: "video", sizeBytes: 800000000 + i, modifiedAt: "2026-12-01T00:00:00Z", starred: false } });
      // LIB-R1-2 e2e: work 01 carries an image child so its cover is an image
      // entry (clickable into the viewer) instead of a video frame.
      if (i === 0) records.push({ account: "synthetic-a", parent: id, entry: { id: `${id}-cover`, name: "cover.jpg", kind: "file", category: "image", sizeBytes: 1200000, modifiedAt: "2026-12-01T00:00:00Z", starred: false } });
      // LUR2-1/R14 e2e: works 40 and 39 carry image covers in landscape and
      // portrait ratios (the sizes live in the drive thumbnail port).
      if (i === 39 || i === 38) records.push({ account: "synthetic-a", parent: id, entry: { id: `${id}-cover`, name: "cover.jpg", kind: "file", category: "image", sizeBytes: 1200000, modifiedAt: "2026-12-01T00:00:00Z", starred: false } });
      if (i % 3 !== 0) {
        records.push({ account: "synthetic-a", parent: id, entry: { id: `${id}-sub`, name: `ABP-${100 + i}.srt`, kind: "file", category: "other", sizeBytes: 42000 + i, modifiedAt: "2026-12-01T00:00:00Z", starred: false } });
      }
      // LIB-B07 e2e: one work with three video rows to measure the first viewport.
      if (i === 4) for (const part of [2, 3]) records.push({ account: "synthetic-a", parent: id, entry: { id: `${id}-video-${part}`, name: `ABP-${100 + i}-part${part}.mp4`, kind: "file", category: "video", sizeBytes: 700000000 + i, modifiedAt: "2026-12-01T00:00:00Z", starred: false } });
    }
    records.push({ account: "synthetic-a", parent: "lib-root-a", entry: { id: "lib-root-a-video", name: "HEYZO-010120-001.mp4", kind: "file", category: "video", sizeBytes: 980000000, modifiedAt: "2026-12-01T00:00:00Z", starred: false } });
  }
  if (options.scenario === "long-title") {
    for (const row of records) {
      if (row.entry.id === "fixture-folder-travel") row.entry.name = "旅行照片非常长的文件夹名称".repeat(18);
      // UI-58: a path that fits in the row at 1440 and does not at 980.
      else if (/^deep-level-[2-5]$/.test(row.entry.id)) row.entry.name += "（二次拍摄的完整素材）";
    }
  }
  if (options.scenario === "m5c-tar") {
    // LC-56: an archive from elsewhere, which the server does not unpack.
    records.push({ account: "synthetic-a", parent: null, entry: { id: "fixture-foreign-tar", name: "外来归档.tar", kind: "file", category: "archive", sizeBytes: 2_097_152, modifiedAt: "2026-11-21T09:00:00+08:00", starred: false } });
  }
  if (options.facetDrill) {
    // BRW-B16 e2e: folders opened from the facet lists sit low in each list (old modifiedAt)
    // so the facet must be scrolled to reach them; each has children.
    records.push(
      { account: "synthetic-a", parent: null, entry: { id: "brw16-starred-folder", name: "星标相册", kind: "folder" as const, category: "folder" as const, sizeBytes: null, modifiedAt: "2026-10-20T09:00:00+08:00", starred: true } },
      { account: "synthetic-a", parent: "brw16-starred-folder", entry: { id: "brw16-star-child-1", name: "星空露营.jpg", kind: "file" as const, category: "image" as const, sizeBytes: 3_200_000, modifiedAt: "2026-10-19T09:00:00+08:00", starred: true } },
      { account: "synthetic-a", parent: "brw16-starred-folder", entry: { id: "brw16-star-child-2", name: "相册说明.txt", kind: "file" as const, category: "doc" as const, sizeBytes: 2048, modifiedAt: "2026-10-18T09:00:00+08:00", starred: false } },
      { account: "synthetic-a", parent: null, entry: { id: "brw16-recent-folder", name: "夏日精选", kind: "folder" as const, category: "folder" as const, sizeBytes: null, modifiedAt: "2026-10-12T09:00:00+08:00", starred: false } },
      { account: "synthetic-a", parent: "brw16-recent-folder", entry: { id: "brw16-recent-child-1", name: "精选原片A.jpg", kind: "file" as const, category: "image" as const, sizeBytes: 4_096, modifiedAt: "2026-10-11T09:00:00+08:00", starred: false } },
      { account: "synthetic-a", parent: "brw16-recent-folder", entry: { id: "brw16-recent-child-2", name: "精选备注.txt", kind: "file" as const, category: "doc" as const, sizeBytes: 1024, modifiedAt: "2026-10-10T09:00:00+08:00", starred: false } },
    );
    // Enough starred rows that the Starred list overflows the viewport with the folder low in it.
    for (let i = 0; i < 26; i += 1) {
      records.push({ account: "synthetic-a", parent: null, entry: {
        id: `brw16-star-fill-${i}`, name: `星标补位-${String(i).padStart(2, "0")}.jpg`, kind: "file", category: "image",
        sizeBytes: 4096, modifiedAt: `2026-11-${String(26 - i).padStart(2, "0")}T09:00:00+08:00`, starred: true,
      } });
    }
    // BRW-B16 recent fill: root-level (added) rows with November modifiedAt. The 0.8.0 rule lists
    // what was added — folder contents never join the Recent list — so only root rows count here.
    for (let i = 0; i < 26; i += 1) {
      records.push({ account: "synthetic-a", parent: null, entry: {
        id: `brw16-recent-fill-${i}`, name: `最近补位-${String(i).padStart(2, "0")}.jpg`, kind: "file", category: "image",
        sizeBytes: 4096, modifiedAt: `2026-11-${String(26 - i).padStart(2, "0")}T08:30:00+08:00`, starred: false,
      } });
    }
  }
  // BRW-B18 e2e: a root folder with enough children to paginate and scroll on both view modes.
  if (options.restoreRows) {
    const n = options.restoreRows;
    records.push({ account: "synthetic-a", parent: null, entry: {
      id: "brw18-folder", name: "撤销演示夹", kind: "folder", category: "folder",
      sizeBytes: null, modifiedAt: "2026-11-20T09:00:00+08:00", starred: false,
    } });
    for (let i = 0; i < n; i += 1) {
      records.push({ account: "synthetic-a", parent: "brw18-folder", entry: {
        id: `brw18-file-${String(i).padStart(2, "0")}`, name: `还原文件-${String(i).padStart(2, "0")}.doc`, kind: "file",
        category: "doc", sizeBytes: 1024 + i, modifiedAt: `2026-11-${String((i % 28) + 1).padStart(2, "0")}T09:00:00+08:00`, starred: false,
      } });
    }
  }
  const changeSubscribers = new Set<(event: { accountScope: string; parents: (string | null)[]; facets: never[] }) => void>();
  const driveSession = { current: "" };

  const baseDelay = options.baseDelayMs ?? 60;

  const sessionPort = createSyntheticSessionPort(options, sessionState, baseDelay);

  function accountFor(expectedSessionId: string) {
    if (expectedSessionId !== sessionState.activeSessionId) {
      throw { code: "session_changed", messageKey: "session.changed", retry: "none" };
    }
    if (showcase) return showcaseAccount.scope;
    return sessionState.attemptCounter % 2 === 1 ? "synthetic-a" : "synthetic-b";
  }

  const readDisplayModes = (key: string): FolderDisplayMode[] => {
    if (options.persistDisplayModes && !displayModes.has(key)) {
      const persisted = loadPersistedDisplayModes(key);
      if (persisted) displayModes.set(key, persisted);
    }
    return displayModes.get(key) ?? [];
  };



  const drivePort = createSyntheticDrivePort(options, accountFor, records, displayModes, changeSubscribers, driveSession, faultState, readDisplayModes, baseDelay, showcase?.thumbnailUrl);

  const transferScenario = options.scenario === "m7b" && options.activeTransfers
    ? "ui-active-transfers"
    : options.scenario;
  const { transferPort, canDownload } = createSyntheticTransferPort({
    scenario: transferScenario,
    baseDelayMs: options.baseDelayMs,
    accountFor,
    ...(showcase ? { seedTasks: showcaseTransfers(records), records } : {}),
  });
  const transferListSwitch = {
    delayMs: options.transferListDelayMs,
    fail: options.transferListFail,
    messageKey: "transfer.sync_failed",
  };
  wrapFirstCall(transferPort, "subscribe", transferListSwitch);

  const uploadPreview = options.scenario.startsWith("m5a-");
  const m5bPreview = options.scenario === "m5b" || options.scenario === "m5c-tar";
  const m7bPreview = options.scenario === "m7b" || options.scenario === "quota-normal" || options.scenario === "quota-near-full";
  const scrapePreview = options.scenario === "library" && Boolean(options.scrape);
  const uploadsPreview = uploadPreview || m5bPreview || scrapePreview || (m7bPreview && !options.activeTransfers);
  const duplicatesPreview = options.scenario === "duplicates";
  const appearancePreview = m7bPreview || duplicatesPreview || options.scenario === "col3-cinema" || showcase;
  const lupConfirmAccount = options.lupState === "confirm"
    ? { label: "测试账号", usedBytes: Math.round((1024 - 98.2) * 1024 ** 3), totalBytes: 1024 * 1024 ** 3 }
    : undefined;
  const account = appearancePreview
    ? createSyntheticAccountPort(
        options.scenario === "quota-near-full" ? "near-full" : options.accountMode,
        options.webManagement,
        showcase ? showcaseAccount : lupConfirmAccount,
      )
    : undefined;
  const brnPreview = options.scenario === "brn";
  const writes = options.scenario.startsWith("m4-") || uploadsPreview || options.scenario === "m7a" || m7bPreview || brnPreview || Boolean(showcase)
    ? attachSyntheticWrites(drivePort, records, accountFor, options.scenario === "m4-scope-change", {
      delayMs: options.writeDelayMs,
      fail: options.writeFailure,
      shiftQuota: account?.quota.shiftUsedBytes,
    })
    : undefined;
  const collections = createSyntheticCollections(accountFor, (account, id) => records.find((row) => row.account === account && row.entry.id === id)?.entry ?? null);
  const libraryPort = createSyntheticLibrary(accountFor, {
    scrape: options.scenario === "library" ? options.scrape : undefined,
    site: options.scenario === "library" ? options.site : undefined,
    works: options.libraryWorks,
    actorPhotoDelayMs: options.actorPhotoDelayMs,
    actorPhotos: options.actorPhotos,
    scrapeStepDelayMs: options.scrapeStepDelayMs,
    scrapeLastCovers: options.scrapeLastCovers,
    organizeStepDelayMs: options.organizeStepDelayMs,
    organizeGroups: options.organizeGroups,
    organizeMode: options.organizeMode,
    subtitleHooks: {
      fileAdded: ({ expectedSessionId, folderId, name }) => {
        try {
          const account = accountFor(expectedSessionId);
          if (records.some((row) => row.account === account && row.parent === folderId && row.entry.name === name)) return;
          records.push({
            account,
            parent: folderId,
            entry: {
              id: `${folderId}-subtitle-zh`,
              name,
              kind: "file",
              category: "other",
              sizeBytes: 48_000,
              modifiedAt: "2026-12-29T00:00:00Z",
              starred: false,
            },
          });
        } catch {
          // The session changed before the preview subtitle finished.
        }
      },
      folderChanged: ({ expectedSessionId, folderId }) => {
        try {
          const account = accountFor(expectedSessionId);
          for (const send of changeSubscribers) send({ accountScope: account, parents: [folderId], facets: [] });
        } catch {
          // The session changed before the preview subtitle finished.
        }
      },
    },
  });
  wrapFirstCall(libraryPort, "rootsList", { delayMs: options.libraryDelayMs, messageKey: "drive.load_failed" });
  wrapFirstCall(libraryPort, "rootsContains", { delayMs: options.libraryMembersFailMs, fail: options.libraryMembersFailMs !== undefined });
  wrapFirstCall(libraryPort, "worksPage", {
    delayMs: options.libraryDelayMs,
    fail: options.libraryFail === "works",
    messageKey: "drive.load_failed",
  });
  if (options.libraryFail === "append") failFirstLaterPage(libraryPort, 24);
  wrapFirstCall(libraryPort, "entitiesPage", {
    delayMs: options.libraryDelayMs,
    fail: options.libraryFail === "entities",
    messageKey: "drive.load_failed",
  });
  failOnDemand(libraryPort, "worksPage");
  failOnDemand(libraryPort, "entitiesPage");
  holdOnDemand(libraryPort, "entitiesPage");
  const history = showcase ? showcaseHistory(showcase) : undefined;
  const collectionWorks = createSyntheticCollectionWorks(records, accountFor, collections.port, options.driveTest,
    showcase
      ? { thumbnailUrl: showcase.thumbnailUrl, history }
      : options.scenario === "library"
        ? {
          thumbnailUrl: () => undefined,
          history: Array.from({ length: 8 }, (_, index) => ({
            entryId: `lib-work-${String(33 + index).padStart(2, "0")}-video`,
            name: `ABP-${132 + index}.mp4`,
            category: "video" as const,
            status: "resumable" as const,
            updatedAt: `2026-12-${String(20 - index).padStart(2, "0")}T00:00:00Z`,
            positionMs: 120_000 + index * 10_000,
            durationMs: 1_200_000,
          })),
        }
        : undefined);
  if (showcase) {
    const listTree = collections.port.listTree;
    let seed: Promise<void> | undefined;
    collections.port.listTree = async (input) => {
      accountFor(input.expectedSessionId);
      seed ??= seedShowcaseCollections(collections.port, input.expectedSessionId);
      await seed;
      return listTree(input);
    };
  }
  if (options.scenario === "col-r10") {
    const listTree = collections.port.listTree.bind(collections.port);
    let seeded = false;
    collections.port.listTree = async (input) => {
      if (!seeded) {
        seeded = true;
        const unknownCol = await collections.port.create({ expectedSessionId: input.expectedSessionId, name: "未知项目", parentId: null });
        const missingCol = await collections.port.create({ expectedSessionId: input.expectedSessionId, name: "已删除项目", parentId: null });
        const known = records.some((row) => row.account === accountFor(input.expectedSessionId) && row.entry.id === "fixture-doc-1") ? ["fixture-doc-1"] : [];
        await collections.port.setMemberships({ expectedSessionId: input.expectedSessionId, entryIds: [...known, "col-r10-unknown"], addCollectionIds: [unknownCol.collectionId], removeCollectionIds: [] });
        await collections.port.setMemberships({ expectedSessionId: input.expectedSessionId, entryIds: [...known, "col-r10-missing"], addCollectionIds: [missingCol.collectionId], removeCollectionIds: [] });
      }
      return listTree(input);
    };
  }
  if (options.scenario === "col3-cinema") {
    const listTree = collections.port.listTree.bind(collections.port);
    let seeded = false;
    collections.port.listTree = async (input) => {
      if (!seeded) {
        seeded = true;
        const account = accountFor(input.expectedSessionId);
        const { works, plain, loose } = seedCinemaRecords(account, records, Boolean(options.cinemaLarge));
        const library = await collections.port.create({ expectedSessionId: input.expectedSessionId, name: "私人影库" });
        const actors = await collections.port.create({ expectedSessionId: input.expectedSessionId, name: "演员" });
        const actor = await collections.port.create({ expectedSessionId: input.expectedSessionId, name: "周屿", parentId: actors.collectionId });
        await collections.port.setMemberships({ expectedSessionId: input.expectedSessionId, entryIds: [...works, plain, loose], addCollectionIds: [library.collectionId], removeCollectionIds: [] });
        await collections.port.setMemberships({ expectedSessionId: input.expectedSessionId, entryIds: works[1] ? [works[1]] : [], addCollectionIds: [actor.collectionId], removeCollectionIds: [] });
      }
      return listTree(input);
    };
  }
  if (options.scenario === "library") {
    const listTree = collections.port.listTree.bind(collections.port); let seeded = false;
    collections.port.listTree = async (input) => {
      if (!seeded) {
        seeded = true;
        const list = await collections.port.create({ expectedSessionId: input.expectedSessionId, name: "预览片单", parentId: null });
        await collections.port.setMemberships({ expectedSessionId: input.expectedSessionId, entryIds: ["lib-work-01", "lib-work-02"], addCollectionIds: [list.collectionId], removeCollectionIds: [] });
      }
      return listTree(input);
    };
  }
  wrapFirstCall(collections.port, "listTree", {
    delayMs: options.collectionsDelayMs,
    messageKey: "drive.load_failed",
  });
  failOnDemand(collections.port, "listTree");
  failOnDemand(collections.port, "listItems");
  const trashPort = options.scenario.startsWith("m4-") || uploadPreview || m7bPreview || Boolean(showcase) ? writes : undefined;
  if (trashPort?.moveToTrash) {
    const move = trashPort.moveToTrash;
    trashPort.moveToTrash = async (input) => { const result = await move(input); collections.purge(input.expectedSessionId, result.filter((item) => item.outcome === "succeeded").map((item) => item.entryId)); return result; };
  }
  if (trashPort?.restore) {
    const restore = trashPort.restore;
    trashPort.restore = async (input) => {
      const result = await restore(input);
      if (result.status !== "restored") return result;
      const restored = result.results.filter((item) => item.outcome === "succeeded").map((item) => item.entryId);
      const account = accountFor(input.expectedSessionId);
      const parents = [...new Set(records.filter((row) => row.account === account && restored.includes(row.entry.id)).map((row) => row.parent))];
      // The host's incremental sync follows the answer and names the folders of the restored rows.
      // Simplified: the preview answers a completely read folder with plain page cursors, where the host
      // with an index sends its local rows and an `lr1:` cursor, and it leaves out the facets that the
      // host names as well (最近添加, 已加星标). So this shows the way of the event, not that of the reload.
      if (parents.length > 0) window.setTimeout(() => { for (const send of changeSubscribers) send({ accountScope: account, parents, facets: [] }); }, 100);
      return result;
    };
  }
  if (trashPort && options.netSnapshots) {
    const baseList = trashPort.list;
    trashPort.loadSnapshot = async () => ({
      items: [{
        id: "preview-trash-snapshot", name: "快照文件.pdf", kind: "file", category: "doc",
        sizeBytes: 1024, purgeAt: null, originalParentId: null,
        originalPathLabel: "全部文件", retentionLabel: null,
      }],
      nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
    });
    trashPort.list = async (input) => {
      if (options.netSnapshotDelayMs) await wait(options.netSnapshotDelayMs);
      if (options.netSnapshotFail) {
        throw { code: "network", messageKey: "drive.network_error", retry: "manual" };
      }
      return baseList(input);
    };
  }
  if (trashPort) {
    wrapFirstCall(trashPort, "list", {
      delayMs: options.trashListDelayMs,
      fail: options.trashListFail,
      messageKey: "trash.load_failed",
    });
  }
  const convertTar = createSyntheticTar(records, (accountScope, parents) => {
    for (const send of changeSubscribers) send({ accountScope, parents, facets: [] });
  });
  const cloudPort = m5bPreview || m7bPreview || scrapePreview
    ? createSyntheticCloud(accountFor, options.bubbleRows ?? 0, {
        netSnapshots: options.netSnapshots,
        netSnapshotFail: options.netSnapshotFail,
        netSnapshotDelayMs: options.netSnapshotDelayMs,
      }, options.linkPreview ?? "", options.clipCreateFail === true, (action, expectedSessionId, entryIds) =>
        convertTar(action, accountFor(expectedSessionId), entryIds)) : undefined;
  if (cloudPort) {
    wrapFirstCall(cloudPort, "removeTask", { delayMs: options.cloudRemoveDelayMs });
    wrapFirstCall(cloudPort, "createTarPack", { delayMs: options.tarDelayMs });
    wrapFirstCall(cloudPort, "unpackTar", { delayMs: options.tarDelayMs });
  }
  const hasClipboardShare = SHARE_PREVIEW_KINDS.has(options.clipboardShare ?? "");
  const clipboardPort: ClipboardPort | undefined = hasClipboardShare
    || options.clipboardMagnet === "magnet" || options.clipboardMagnet === "ed2k"
    || options.clipboardMagnet === "pending" || options.clipboardMagnet === "long"
    ? createSyntheticClipboardPort({
      share: hasClipboardShare
        ? { ...CLIP1_PREVIEW_SHARE_HIT, hasPasscode: options.clipboardShare === "share-pass" }
        : null,
      magnet: options.clipboardMagnet === "magnet" ? CLIP2_PREVIEW_MAGNET_HIT
        : options.clipboardMagnet === "ed2k" ? CLD_LINK_PREVIEW_ED2K_HIT
          : options.clipboardMagnet === "long" ? CLIP2_PREVIEW_LONG_HIT : null,
      pending: options.clipboardMagnet === "pending" ? [MAG1_PREVIEW_PENDING_HIT] : [],
    })
    : undefined;
  const clipSharePort: ClipShareCardPort | undefined = hasClipboardShare
    ? createSyntheticClipSharePort(options.clipboardShare)
    : undefined;
  const archivePort = m5bPreview || m7bPreview ? createSyntheticArchive(accountFor, { emptyFolder: options.archiveEmpty, run: options.archiveRun }) : undefined;
  if (archivePort) {
    wrapFirstCall(archivePort, "listEntries", {
      delayMs: options.archiveDelayMs,
      fail: options.archiveFail,
      messageKey: "drive.load_failed",
    });
  }
  const search = options.scenario === "m7a" || m7bPreview || brnPreview || showcase
    ? createSyntheticSearch(accountFor, options.searchPhase ?? "active", options.searchDelayMs, records)
    : undefined;
  if (search) wrapFirstCall(search.searchPort, "query", { fail: options.searchFail, messageKey: "drive.load_failed" });
  const settingsPort = m7bPreview || options.scenario === "col3-cinema" || Boolean(showcase)
    ? createSyntheticSettingsPort(options.settingsMode, {
      cliPreference: options.cliPreference,
      saiParts: options.saiParts,
      saiDeleteFail: options.saiDeleteFail,
    })
    : undefined;
  if (settingsPort) wrapFirstCall(settingsPort, "update", { delayMs: options.settingsSaveDelayMs });
  if (settingsPort?.deleteSubtitleAiParts) {
    wrapFirstCall(settingsPort as Required<typeof settingsPort>, "deleteSubtitleAiParts", { delayMs: options.saiDeleteDelayMs });
  }
  const accountPort = account?.port;
  const duplicatesPort = duplicatesPreview || Boolean(showcase)
    ? createSyntheticDuplicatesPort(duplicatePreviewDriveFixtures, { firstFindDelayMs: options.duplicatesDelayMs })
    : undefined;
  if (duplicatesPort && options.duplicatesFail) {
    wrapFirstCall(duplicatesPort, "find", {
      fail: options.duplicatesFail,
      messageKey: "drive.load_failed",
    });
  }
  const uploadPorts = uploadsPreview
    ? syntheticUploads(transferPort, accountFor, options.scenario === "m5a-upload-recovery", Boolean(options.uploadPending), options.lupState)
    : undefined;
  if (uploadPorts) wrapFirstCall(uploadPorts.transferPort, "subscribe", transferListSwitch);
  return {
    sessionPort, drivePort, collectionsPort: collections.port, collectionWorksPort: collectionWorks, ...(libraryPort ? { libraryPort } : {}), duplicatesPort, transferPort, canDownload, trashPort,
    ...(search ? { searchPort: search.searchPort, searchCalls: search.calls } : {}),
    ...(history ? { historyPort: createSyntheticHistoryPort("history-list", history, { delayMs: options.historyListDelayMs, messageKey: "drive.load_failed" }) } : {}),
    ...(settingsPort ? { settingsPort } : {}),
    ...(accountPort ? { accountPort, accountQuotaTest: account!.quota } : {}),
    tarNameManagedByServer: options.tarName === "server",
    ...(options.scenario === "drive-events" || options.scenario === "col3-cinema" || options.scenario === "library" ? { driveChangeTest: { emitForRoot: () => {
      const account = accountFor(driveSession.current);
      records.push({ account, parent: null, entry: {
        id: "drive-event-new", name: "事件新增文件.txt", kind: "file", category: "doc", sizeBytes: 128,
        modifiedAt: "2026-11-28T01:00:00Z", starred: false,
      } });
      for (const send of changeSubscribers) send({ accountScope: account, parents: [null], facets: [] });
    }, emitForFolder: (folderId) => { const account = accountFor(driveSession.current); for (const send of changeSubscribers) send({ accountScope: account, parents: [folderId], facets: [] }); },
    changeCinemaFolder: (folderId, change) => {
      const account = accountFor(driveSession.current);
      const row = records.find((record) => record.account === account && record.entry.id === folderId);
      if (!row) return;
      const parents = [row.parent, row.entry.id];
      if (change.trashed) records.splice(records.indexOf(row), 1);
      else {
        if (change.parent !== undefined) row.parent = change.parent;
        if (change.name !== undefined) row.entry.name = change.name;
      }
      for (const send of changeSubscribers) send({ accountScope: account, parents, facets: [] });
    }, addCover: (folderId, name = "fanart.jpg") => {
      if (!sessionState.activeSessionId) return;
      const account = accountFor(sessionState.activeSessionId);
      if (!records.some((record) => record.account === account && record.entry.id === folderId)) return;
      const id = `${folderId}-fanart`;
      if (!records.some((record) => record.account === account && record.entry.id === id)) {
        records.push({ account, parent: folderId, entry: {
          id, name, kind: "file", category: "image", sizeBytes: 489_894,
          modifiedAt: "2026-12-29T00:00:00Z", starred: false,
        } });
      }
      for (const send of changeSubscribers) send({ accountScope: account, parents: [folderId], facets: [] });
    } } } : {}),
    ...(uploadPorts ?? {}),
    ...(cloudPort ? { cloudPort } : {}),
    ...(clipboardPort ? { clipboardPort } : {}),
    ...(clipSharePort ? { clipSharePort } : {}),
    canCreateCloud: Boolean(cloudPort),
    canListCloud: Boolean(cloudPort),
    canReconcileCloud: Boolean(cloudPort),
    canRemoveCloud: Boolean(cloudPort),
    ...(archivePort ? { archivePort } : {}),
    canArchive: Boolean(archivePort),
    canExtractArchive: Boolean(archivePort),
  };
}
