import type { DriveListInput, DriveListOutput, DrivePort, FolderDisplayMode } from "../../src/features/files";
import type { LoginMethod, SessionPort, SessionStartCallbacks } from "../../src/features/login";
import type { TransferEvent, TransferPort, TransferTask } from "../../src/features/transfers";
import type { UploadAdmission, UploadCandidate, UploadPort } from "../../src/features/uploads";
import type { CloudPort } from "../../src/features/cloud-downloads";
import type { ArchivePort } from "../../src/features/archive";
import { directoryEntries, driveFixtures, duplicatePreviewDriveFixtures, entryDetails } from "../fixtures/drive";
import { createSyntheticTransferPort } from "./transfers";
import { makeSyntheticSvgUrl } from "./viewer";
import type { TrashPort } from "../../src/features/trash";
import { attachSyntheticWrites } from "./writes";
import { createSyntheticCloud } from "./cloud";
import { createSyntheticArchive } from "./archive";
import { createSyntheticSearch, type PreviewSearchPhase } from "./search";
import type { SearchPort } from "../../src/features/search";
import { createSyntheticSettingsPort, type PreviewSettingsMode } from "./settings";
import {
  CLIP1_PREVIEW_SHARE_HIT,
  CLIP2_PREVIEW_MAGNET_HIT,
  MAG1_PREVIEW_PENDING_HIT,
  createSyntheticClipboardPort,
} from "./clipboard";
import type { ClipboardPort } from "../../src/features/clipboard";
import type { SettingsPort } from "../../src/features/settings";
import { createSyntheticAccountPort, type PreviewAccountMode, type PreviewAccountQuotaHandle } from "./account";
import type { AccountPort } from "../../src/features/account";
import type { CollectionsPort } from "../../src/domain/collections";
import { createSyntheticCollections } from "./collections";
import type { DuplicatesPort } from "../../src/domain/duplicates";
import { createSyntheticDuplicatesPort } from "./duplicates";
import {
  createDriveFaultState,
  detailFaultAnswer,
  facetFaultAnswer,
  folderFaultAnswer,
  loadPersistedDisplayModes,
  savePersistedDisplayModes,
} from "./driveFaults";

export type PreviewScenarioId =
  | "normal"
  | "long-title"
  | "pagination"
  | "auth-slow"
  | "auth-launch-fail"
  | "auth-storage-fail"
  | "lgn-password-ok"
  | "lgn-password-denied"
  | "lgn-phone-ok"
  | "lgn-phone-wrong-code"
  | "lgn-phone-unregistered"
  | "lgn-qr-success"
  | "lgn-qr-expired"
  | "lgn-qr-denied"
  | "lgn-qr-scanned"
  | "root-fail-once"
  | "append-fail-once"
  | "slow-travel-race"
  | "details-fail-once"
  | "pagination-evicted"
  | "transfer-fail-once"
  | "transfer-capability-off"
  | "transfer-dest-unavailable"
  | "transfer-pick-cancel"
  | "transfer-missing-file"
  | "transfer-delete-fail"
  | "transfer-mixed"
  | "ui-active-transfers"
  | "m4-writes"
  | "m4-scope-change"
  | "m4-create-load-fail"
  | "m5a-uploads"
  | "m5a-upload-recovery"
  | "m5b"
  | "m5c-tar"
  | "large-folder"
  | "m7a"
  | "m7b"
  | "brn"
  | "quota-normal"
  | "quota-near-full"
  | "viewer-image-ok"
  | "viewer-load-fail"
  | "viewer-single"
  | "viewer-portrait"
  | "viewer-boundary"
  | "viewer-preview-unsupported"
  | "viewer-text-ok"
  | "viewer-text-truncated"
  | "history-list"
  | "history-grid"
  | "history-empty"
  | "history-error"
  | "drive-events"
  | "col-r10"
  | "duplicates";

export interface PreviewPortsOptions {
  scenario: PreviewScenarioId;
  baseDelayMs?: number;
  geometry?: boolean;
  searchPhase?: PreviewSearchPhase;
  settingsMode?: PreviewSettingsMode;
  accountMode?: PreviewAccountMode;
  webManagement?: boolean;
  activeTransfers?: boolean;
  /** BUB-2a: extra active cloud rows so the bubble list overflows. */
  bubbleRows?: number;
  appendError?: "network" | "decode" | "session_changed";
  facetFail?: "initial" | "append";
  facetPaging?: "contract";
  persistDisplayModes?: boolean;
  /** BRW-B13 preview harness: hold write receipts so tests can observe optimistic UI. */
  writeDelayMs?: number;
  /** R63-3 preview harness: hold the search query so the search loading state can be observed. */
  searchDelayMs?: number;
  /** BRW-B16 preview harness: seed a low-position folder with children into both facets, scrolled lists included. */
  facetDrill?: boolean;
  writeFailure?: "trash" | "rename" | "star";
  /** CLIP-1 preview harness: "share" seeds a synthetic clipboard share hit. */
  clipboardShare?: string;
  /** CLIP-2/MAG-1 preview harness: "magnet" seeds a clipboard magnet hit, "pending" an external one. */
  clipboardMagnet?: string;
  driveTest?: {
    beforeList: (input: DriveListInput) => Promise<void>;
    gets: { entryId: string; localOnly: boolean }[];
    facets?: { facet: string; cursor: string | null; itemCount: number }[];
    thumbnailCalls?: { entryId: string; modifiedAt?: string | null }[];
  };
  /** STU-B04 preview harness: serve a persisted first page, then delay/fail the refresh. */
  netSnapshots?: boolean;
  netSnapshotFail?: boolean;
  netSnapshotDelayMs?: number;
}

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export function createSyntheticPorts(options: PreviewPortsOptions): {
  sessionPort: SessionPort;
  drivePort: DrivePort;
  collectionsPort: CollectionsPort;
  duplicatesPort?: DuplicatesPort;
  transferPort: TransferPort;
  canDownload: boolean;
  uploadPort?: UploadPort;
  trashPort?: TrashPort;
  cloudPort?: CloudPort;
  canCreateCloud: boolean;
  canListCloud: boolean;
  canReconcileCloud: boolean;
  canRemoveCloud: boolean;
  archivePort?: ArchivePort;
  canArchive: boolean;
  canExtractArchive: boolean;
  searchPort?: SearchPort;
  searchCalls?: { query: number; status: number; rebuild: number; cancel: number };
  settingsPort?: SettingsPort;
  accountPort?: AccountPort;
  accountQuotaTest?: PreviewAccountQuotaHandle;
  tarNameManagedByServer: boolean;
  driveChangeTest?: { emitForRoot: () => void };
} {
  let attemptCounter = 0;
  let activeTimers = new Map<string, number[]>();
  let authAttempts = 0;
  const faultState = createDriveFaultState();
  let activeSessionId: string | null = null;
  // Preview data is deliberately session-local. Product persistence belongs
  // to the Rust display-mode store; preview must not mutate browser storage.
  const displayModes = new Map<string, FolderDisplayMode[]>();
  const records = driveFixtures.map((row) => ({ ...row, entry: { ...row.entry } }));
  if (options.scenario === "duplicates") records.push(...duplicatePreviewDriveFixtures);
  if (options.scenario === "long-title") {
    for (const row of records) {
      if (row.entry.id === "fixture-folder-travel") row.entry.name = "旅行照片非常长的文件夹名称".repeat(18);
    }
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
    for (let i = 0; i < 20; i += 1) {
      records.push({ account: "synthetic-a", parent: null, entry: {
        id: `brw16-star-fill-${i}`, name: `星标补位-${String(i).padStart(2, "0")}.jpg`, kind: "file", category: "image",
        sizeBytes: 4096, modifiedAt: `2026-11-${String(19 - (i % 18)).padStart(2, "0")}T09:00:00+08:00`, starred: true,
      } });
    }
  }
  const changeSubscribers = new Set<(event: { accountScope: string; parents: (string | null)[]; facets: never[] }) => void>();
  let activeDriveSession = "";

  const baseDelay = options.baseDelayMs ?? 60;

  const clearTimers = (attemptId: string) => {
    const ids = activeTimers.get(attemptId) ?? [];
    for (const id of ids) {
      window.clearTimeout(id);
    }
    activeTimers.delete(attemptId);
  };

  const attemptCallbacks = new Map<string, SessionStartCallbacks>();
  let phoneWrongCodeUsed = false;

  // Deterministic placeholder pattern; the real QR SVG is rendered natively by the desktop crate.
  const fakeQrSvg = (seed: number) => {
    const cells: string[] = [];
    for (let y = 0; y < 21; y += 1) {
      for (let x = 0; x < 21; x += 1) {
        const inFinder = (x < 7 && y < 7) || (x > 13 && y < 7) || (x < 7 && y > 13);
        const finderRing = inFinder && (x % 6 === 0 || y % 6 === 0 || (x > 1 && x < 5 && y > 1 && y < 5) || (x > 15 && (x - 14) % 4 !== 2) || (y > 15 && (y - 14) % 4 !== 2));
        if (finderRing || (!inFinder && (x * 31 + y * 17 + seed * 7) % 5 < 2)) cells.push(`<rect x="${x}" y="${y}" width="1" height="1"/>`);
      }
    }
    return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" shape-rendering="crispEdges"><rect width="21" height="21" fill="#ffffff"/><g fill="#111111">${cells.join("")}</g></svg>`;
  };

  const sessionPort: SessionPort = {
    async startLogin(method: LoginMethod, callbacks: SessionStartCallbacks) {
      authAttempts += 1;
      if (options.scenario === "auth-launch-fail" && authAttempts === 1) {
        throw {
          code: "launch_failed",
          messageKey: "auth.launch_failed",
          retry: "manual",
        };
      }

      attemptCounter += 1;
      const attemptId = `preview-attempt-${attemptCounter}`;
      const waitMs = options.scenario === "auth-slow" ? 900 : baseDelay;
      const verifyMs = options.scenario === "auth-slow" ? 250 : baseDelay;
      attemptCallbacks.set(attemptId, callbacks);
      const timers: number[] = [];

      const finish = () => {
        if (options.scenario === "auth-storage-fail" && authAttempts === 1) {
          callbacks.onResult({
            ok: false,
            attemptId,
            error: {
              code: "storage_failed",
              messageKey: "auth.storage_failed",
              retry: "manual",
            },
          });
          return;
        }
        const sessionId = `fixture-session-${attemptCounter}`;
        activeSessionId = sessionId;
        callbacks.onResult({
          ok: true,
          attemptId,
          session: {
            sessionId,
            accountLabel: attemptCounter % 2 === 1 ? "演示账号 A" : "演示账号 B",
          },
        });
      };

      if (method.kind === "provider") {
        callbacks.onWaitingBrowser(attemptId);
        timers.push(window.setTimeout(() => {
          callbacks.onReturnedToApp(attemptId);
        }, waitMs));
        timers.push(window.setTimeout(finish, waitMs + verifyMs));
      } else if (method.kind === "password") {
        if (options.scenario === "lgn-password-denied") {
          timers.push(window.setTimeout(() => {
            callbacks.onResult({
              ok: false,
              attemptId,
              error: { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" },
            });
          }, waitMs));
        } else {
          timers.push(window.setTimeout(() => {
            callbacks.onReturnedToApp(attemptId);
          }, waitMs));
          timers.push(window.setTimeout(finish, waitMs + verifyMs));
        }
      } else if (method.kind === "phoneCode") {
        timers.push(window.setTimeout(() => {
          callbacks.onCodeSent(attemptId);
        }, waitMs));
      } else {
        const expiring = options.scenario === "lgn-qr-expired";
        const denied = options.scenario === "lgn-qr-denied";
        // Fixed pacing so the QR states remain observable even with delayMs=0.
        timers.push(window.setTimeout(() => {
          callbacks.onQrReady(attemptId, fakeQrSvg(attemptCounter), expiring ? 3 : 120);
        }, 200));
        timers.push(window.setTimeout(() => {
          callbacks.onWaitingScan(attemptId);
        }, 500));
        if (expiring) {
          timers.push(window.setTimeout(() => {
            callbacks.onResult({
              ok: false,
              attemptId,
              error: { code: "auth_expired", messageKey: "auth.expired", retry: "manual" },
            });
          }, 3200));
        } else if (options.scenario === "lgn-qr-scanned") {
          // R12d-②: the phone scanned and the desktop waits for consent.
          timers.push(window.setTimeout(() => callbacks.onQrScanned(attemptId), 900));
        } else if (denied) {
          // R12: the poll sees access_denied while the ticket itself is still valid.
          timers.push(window.setTimeout(() => {
            callbacks.onResult({
              ok: false,
              attemptId,
              error: { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" },
            });
          }, 1200));
        } else {
          timers.push(window.setTimeout(finish, 1600));
        }
      }

      activeTimers.set(attemptId, timers);
      return { attemptId };
    },

    async submitLoginCode(attemptId: string, code: string) {
      const callbacks = attemptCallbacks.get(attemptId);
      if (!callbacks) {
        throw { code: "session_changed", messageKey: "session.changed", retry: "none" };
      }
      if (options.scenario === "lgn-phone-wrong-code" && !phoneWrongCodeUsed) {
        phoneWrongCodeUsed = true;
        throw { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" };
      }
      void code;
      const waitMs = baseDelay;
      const settled = options.scenario === "lgn-phone-unregistered"
        ? () => {
            callbacks.onResult({
              ok: false,
              attemptId,
              error: { code: "phone_not_registered", messageKey: "auth.phone_not_registered", retry: "manual" },
            });
          }
        : () => {
            const sessionId = `fixture-session-${attemptCounter}`;
            activeSessionId = sessionId;
            callbacks.onResult({
              ok: true,
              attemptId,
              session: { sessionId, accountLabel: "演示账号 A" },
            });
          };
      window.setTimeout(() => {
        callbacks.onReturnedToApp(attemptId);
      }, waitMs);
      window.setTimeout(settled, waitMs * 2);
    },

    async cancelLogin(attemptId: string) {
      clearTimers(attemptId);
      attemptCallbacks.delete(attemptId);
    },

    async logout(sessionId: string) {
      if (activeSessionId === sessionId) {
        activeSessionId = null;
      }
    },
  };

  function accountFor(expectedSessionId: string) {
    if (expectedSessionId !== activeSessionId) {
      throw { code: "session_changed", messageKey: "session.changed", retry: "none" };
    }
    return attemptCounter % 2 === 1 ? "synthetic-a" : "synthetic-b";
  }

  const readDisplayModes = (key: string): FolderDisplayMode[] => {
    if (options.persistDisplayModes && !displayModes.has(key)) {
      const persisted = loadPersistedDisplayModes(key);
      if (persisted) displayModes.set(key, persisted);
    }
    return displayModes.get(key) ?? [];
  };

  const notFound = { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };
  const pinsByAccount = new Map<string, import("../../src/features/files/state/types").LocalPin[]>();
  const drivePort: DrivePort = {
    async listPins(input) { return [...(pinsByAccount.get(accountFor(input.expectedSessionId)) ?? [])]; },
    async pinEntry(input) {
      const account = accountFor(input.expectedSessionId);
      pinsByAccount.set(account, [input.pin, ...(pinsByAccount.get(account) ?? []).filter((pin) => pin.entryId !== input.pin.entryId)]);
    },
    async unpinEntry(input) {
      const account = accountFor(input.expectedSessionId);
      pinsByAccount.set(account, (pinsByAccount.get(account) ?? []).filter((pin) => pin.entryId !== input.entryId));
    },
    async listDirectory(input: DriveListInput): Promise<DriveListOutput> {
      activeDriveSession = input.expectedSessionId;
      await options.driveTest?.beforeList(input);
      const delay =
        options.scenario === "slow-travel-race" && input.parentId === "fixture-folder-travel"
          ? 700
          : baseDelay;

      await wait(delay);

      const account = accountFor(input.expectedSessionId);

      const fault = folderFaultAnswer(options, faultState, input);
      if (fault) return fault;
      const entries = directoryEntries(account, input, Boolean(options.geometry), records);
      if (!entries) throw notFound;
      const width = input.parentId === "fixture-folder-travel" ? 4 : input.parentId === "fixture-folder-dup" ? 1 : 8;
      const start = input.cursor ? Number(input.cursor) : 0;
      const end = start + width;
      const repeated = input.parentId === "fixture-folder-dup" && start > 0;
      return {
        items: entries.slice(start, end).map((entry) => ({ ...entry })),
        nextCursor: repeated ? input.cursor! : end < entries.length ? String(end) : null,
      };
    },
    async getEntry(input) {
      options.driveTest?.gets.push({ entryId: input.entryId, localOnly: input.localOnly === true });
      await wait(baseDelay);
      const account = accountFor(input.expectedSessionId);
      // COL-R10 preview: an index-miss entry the provider cannot confirm either way.
      if (options.scenario === "col-r10" && input.entryId === "col-r10-unknown") {
        throw { code: "network", messageKey: "drive.network_error", retry: "manual" };
      }
      const faultDetail = detailFaultAnswer(options, faultState, input.entryId);
      if (faultDetail) return faultDetail;
      const detail = entryDetails(account, input.entryId, records);
      if (!detail) throw notFound;
      return detail;
    },
    async requestThumbnailHandles(input) {
      // A gradient per entry (stable hue from the id) so screenshots and the pixel
      // gate show a realistic thumbnail instead of a stretched 1x1 pixel.
      options.driveTest?.thumbnailCalls?.push(...input.entries);
      const hueOf = (id: string) => [...id].reduce((sum, ch) => (sum * 31 + ch.charCodeAt(0)) % 360, 7);
      return input.entries.map((item) => ({
        entryId: item.entryId,
        url: item.entryId === "thumb-fail" ? "invalid://broken" : makeSyntheticSvgUrl("", 320, 200, hueOf(item.entryId)),
      }));
    },
    async cancelThumbnails() {
      // No-op in preview mode.
    },
    async displayList(input) {
      const account = accountFor(input.expectedSessionId);
      return { entries: readDisplayModes(`${options.scenario}:${account}`) };
    },
    async displaySet(input) {
      const account = accountFor(input.expectedSessionId);
      const key = `${options.scenario}:${account}`;
      const entries = readDisplayModes(key);
      const isGlobal = input.folderKey === "global";
      const prev = entries.find((e) => e.folderKey === input.folderKey);
      const merged: FolderDisplayMode = {
        folderKey: input.folderKey,
        sortField: input.sortField ?? prev?.sortField ?? null,
        sortDirection: input.sortDirection ?? prev?.sortDirection ?? null,
        pinFoldersTop: input.pinFoldersTop ?? prev?.pinFoldersTop ?? null,
        viewType: input.viewType ?? prev?.viewType ?? null,
        orderSettingGlobal: isGlobal ? (input.orderSettingGlobal ?? prev?.orderSettingGlobal ?? false) : false,
        viewSettingGlobal: isGlobal ? (input.viewSettingGlobal ?? prev?.viewSettingGlobal ?? false) : false,
        updatedAtMs: Date.now(),
      };
      const next = entries.filter((e) => e.folderKey !== input.folderKey);
      next.push(merged);
      displayModes.set(key, next);
      if (options.persistDisplayModes) savePersistedDisplayModes(key, next);
      return merged;
    },
    subscribeChanges(input, onEvent) {
      activeDriveSession = input.expectedSessionId;
      changeSubscribers.add(onEvent);
      return () => changeSubscribers.delete(onEvent);
    },
  };
  if (options.scenario === "m7a" || options.scenario === "m7b" || options.scenario === "brn" || options.facetFail || options.facetPaging === "contract") {
    // M7a only: facet nav must stay hidden in every other golden scenario.
    drivePort.listFacet = async (input) => {
      await wait(baseDelay);
      const account = accountFor(input.expectedSessionId);
      const fault = facetFaultAnswer(options, faultState, input, records, account);
      if (fault) return fault;
      const rows = records.filter((record) => record.account === account);
      const entries = rows
        .filter((record) => (input.facet === "starred" ? record.entry.starred : true))
        .filter((record) => {
          switch (input.filterCategory ?? "all") {
            case "folder": return record.entry.kind === "folder";
            case "video": return record.entry.category === "video";
            case "file": return record.entry.kind === "file";
            default: return true;
          }
        })
        .map((record) => record.entry)
        .sort((a, b) => (b.modifiedAt ?? "").localeCompare(a.modifiedAt ?? ""));
      const start = input.cursor ? Number(input.cursor) : 0;
      const width = 8;
      return {
        items: entries.slice(start, start + width).map((entry) => ({ ...entry })),
        nextCursor: start + width < entries.length ? String(start + width) : null,
      };
    };
  }

  const transferScenario = options.scenario === "m7b" && options.activeTransfers
    ? "ui-active-transfers"
    : options.scenario;
  const { transferPort, canDownload } = createSyntheticTransferPort({
    scenario: transferScenario,
    baseDelayMs: options.baseDelayMs,
    accountFor,
  });

  const uploadPreview = options.scenario.startsWith("m5a-");
  const m5bPreview = options.scenario === "m5b" || options.scenario === "m5c-tar";
  const m7bPreview = options.scenario === "m7b" || options.scenario === "quota-normal" || options.scenario === "quota-near-full";
  const uploadsPreview = uploadPreview || m5bPreview || (m7bPreview && !options.activeTransfers);
  const duplicatesPreview = options.scenario === "duplicates";
  const account = m7bPreview || duplicatesPreview
    ? createSyntheticAccountPort(options.scenario === "quota-near-full" ? "near-full" : options.accountMode, options.webManagement)
    : undefined;
  const brnPreview = options.scenario === "brn";
  const writes = options.scenario.startsWith("m4-") || uploadsPreview || options.scenario === "m7a" || m7bPreview || brnPreview
    ? attachSyntheticWrites(drivePort, records, accountFor, options.scenario === "m4-scope-change", {
      delayMs: options.writeDelayMs,
      fail: options.writeFailure,
      shiftQuota: account?.quota.shiftUsedBytes,
    })
    : undefined;
  const collections = createSyntheticCollections(accountFor, (account, id) => records.find((row) => row.account === account && row.entry.id === id)?.entry ?? null);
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
  const trashPort = options.scenario.startsWith("m4-") || uploadPreview || m7bPreview ? writes : undefined;
  if (trashPort?.moveToTrash) {
    const move = trashPort.moveToTrash;
    trashPort.moveToTrash = async (input) => { const result = await move(input); collections.purge(input.expectedSessionId, result.filter((item) => item.outcome === "succeeded").map((item) => item.entryId)); return result; };
  }
  if (trashPort && options.netSnapshots) {
    const baseList = trashPort.list;
    trashPort.loadSnapshot = async () => ({
      items: [{
        id: "preview-trash-snapshot", name: "快照文件.pdf", kind: "file", category: "doc",
        sizeBytes: 1024, deletedAt: null, originalParentId: null,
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
  const cloudPort = m5bPreview || m7bPreview
    ? createSyntheticCloud(accountFor, options.bubbleRows ?? 0, {
        netSnapshots: options.netSnapshots,
        netSnapshotFail: options.netSnapshotFail,
        netSnapshotDelayMs: options.netSnapshotDelayMs,
      }) : undefined;
  const clipboardPort: ClipboardPort | undefined = options.clipboardShare === "share"
    || options.clipboardMagnet === "magnet" || options.clipboardMagnet === "pending"
    ? createSyntheticClipboardPort({
      share: options.clipboardShare === "share" ? CLIP1_PREVIEW_SHARE_HIT : null,
      magnet: options.clipboardMagnet === "magnet" ? CLIP2_PREVIEW_MAGNET_HIT : null,
      pending: options.clipboardMagnet === "pending" ? [MAG1_PREVIEW_PENDING_HIT] : [],
    })
    : undefined;
  const archivePort = m5bPreview || m7bPreview ? createSyntheticArchive(accountFor) : undefined;
  const search = options.scenario === "m7a" || m7bPreview || brnPreview
    ? createSyntheticSearch(accountFor, options.searchPhase ?? "active", options.searchDelayMs)
    : undefined;
  const settingsPort = m7bPreview
    ? createSyntheticSettingsPort(options.settingsMode)
    : undefined;
  const accountPort = account?.port;
  const duplicatesPort = duplicatesPreview ? createSyntheticDuplicatesPort(duplicatePreviewDriveFixtures) : undefined;
  return {
    sessionPort, drivePort, collectionsPort: collections.port, duplicatesPort, transferPort, canDownload, trashPort,
    ...(search ? { searchPort: search.searchPort, searchCalls: search.calls } : {}),
    ...(settingsPort ? { settingsPort } : {}),
    ...(accountPort ? { accountPort, accountQuotaTest: account!.quota } : {}),
    tarNameManagedByServer: false,
    ...(options.scenario === "drive-events" ? { driveChangeTest: { emitForRoot: () => {
      const account = accountFor(activeDriveSession);
      records.push({ account, parent: null, entry: {
        id: "drive-event-new", name: "事件新增文件.txt", kind: "file", category: "doc", sizeBytes: 128,
        modifiedAt: "2026-11-28T01:00:00Z", starred: false,
      } });
      for (const send of changeSubscribers) send({ accountScope: account, parents: [null], facets: [] });
    } } } : {}),
    ...(uploadsPreview ? syntheticUploads(transferPort, accountFor, options.scenario === "m5a-upload-recovery") : {}),
    ...(cloudPort ? { cloudPort } : {}),
    ...(clipboardPort ? { clipboardPort } : {}),
    canCreateCloud: Boolean(cloudPort),
    canListCloud: Boolean(cloudPort),
    canReconcileCloud: Boolean(cloudPort),
    canRemoveCloud: Boolean(cloudPort),
    ...(archivePort ? { archivePort } : {}),
    canArchive: Boolean(archivePort),
    canExtractArchive: Boolean(archivePort),
  };
}

function syntheticUploads(
  downloads: TransferPort, accountFor: (id: string) => string, recovery: boolean,
): { transferPort: TransferPort; uploadPort: UploadPort } {
  let session: string | undefined;
  let revision = 0;
  let sequence = 0;
  let filePicks = 0;
  let downloadTasks: TransferTask[] = [];
  const tasks = new Map<string, TransferTask>();
  const grants = new Map<string, UploadCandidate[]>();
  const requests = new Map<string, UploadAdmission>();
  const subscribers = new Set<(event: TransferEvent) => void>();
  function activate(id: string) {
    accountFor(id);
    if (session === id) return;
    session = id;
    revision = 0;
    filePicks = 0;
    downloadTasks = [];
    tasks.clear();
    grants.clear();
    requests.clear();
  }
  const snapshot = (sessionId: string) => ({ sessionId, revision, tasks: [...downloadTasks, ...tasks.values()] });
  const emit = (id: string) => {
    revision += 1;
    for (const send of subscribers) send({ kind: "snapshot", ...snapshot(id) });
  };
  const candidate = (id: string, name: string, size: number): UploadCandidate => ({
    sourceGrantId: id, kind: "file", displayName: name, relativeDir: "", fileCount: 1,
    totalBytes: size, emptyDirectoryCount: 0,
  });

  const uploadPort: UploadPort = {
    async pickUploadSources({ mode, expectedSessionId }) {
      activate(expectedSessionId);
      if (mode === "files" && ++filePicks === 2 && !recovery) return { cancelled: true, candidates: [] };
      if (mode === "folder") {
        const nested = { ...candidate("preview-folder", "nested.txt", 300), relativeDir: "旅行资料/备份" };
        grants.set(nested.sourceGrantId, [nested]);
        return { cancelled: false, candidates: [{
          ...nested, kind: "directory", displayName: "旅行资料", relativeDir: "", emptyDirectoryCount: 1,
        }] };
      }
      const files = filePicks === 1
        ? [candidate("preview-doc-1", "会议议程.pdf", 880640), candidate("preview-doc-2", "会议议程.pdf", 2400),
          candidate("preview-image", "展位平面图.png", 2_400_000)]
        : [candidate(`preview-doc-${filePicks + 2}`, "会议议程.pdf", 1300)];
      for (const file of files) grants.set(file.sourceGrantId, [file]);
      return { cancelled: false, candidates: files };
    },
    async enqueueUpload({ expectedSessionId, requestId, sourceGrantIds, targetFolderId }) {
      activate(expectedSessionId);
      const replay = requests.get(requestId);
      if (replay) return replay;
      const items = [...new Set(sourceGrantIds)].flatMap((id) => (grants.get(id) ?? []).map((source) => ({
        candidate: source, uploadId: `preview-up-${++sequence}`, errorCode: null, emptyDirectory: false,
      })));
      for (const { uploadId, candidate: source } of items) {
        tasks.set(uploadId, {
          transferId: uploadId, sourceEntryId: "", queueKind: "upload", targetFolderId,
          name: source.displayName, category: "doc", state: "queued", totalBytes: source.totalBytes,
          transferredBytes: 0, speedBytesPerSec: null, destinationLabel: targetFolderId ? "选定文件夹" : "根目录",
          completedAt: null, canDeleteLocalFile: false,
        });
      }
      const result = { requestId, items, acceptedCount: items.length, rejectedCount: 0, expandedFileCount: items.length,
        emptyDirectoryCount: Number(sourceGrantIds.includes("preview-folder")) };
      requests.set(requestId, result);
      emit(expectedSessionId);
      await wait(0);
      if (expectedSessionId === session) {
        for (const { uploadId, candidate: source } of items) {
          const task = tasks.get(uploadId);
          if (!task || task.state !== "queued") continue;
          const code = recovery && uploadId === "preview-up-1" ? "source_changed"
            : recovery && uploadId === "preview-up-2" ? "outcome_unknown" : null;
          tasks.set(uploadId, code ? {
            ...task, state: "failed", error: { code, messageKey: `upload.${code}`,
              retry: code === "outcome_unknown" ? "reconcile" : "none" },
          } : { ...task, state: "completed", transferredBytes: source.totalBytes, completedAt: "2026-11-23T10:00:00Z" });
        }
        emit(expectedSessionId);
      }
      return result;
    },
    async reconcileUpload({ expectedSessionId, uploadId }) {
      activate(expectedSessionId);
      const task = tasks.get(uploadId);
      if (task?.error?.code !== "outcome_unknown") return { outcome: "failed" };
      tasks.set(uploadId, { ...task, state: "completed", transferredBytes: task.totalBytes ?? 0,
        error: undefined, completedAt: "2026-11-23T10:00:00Z" });
      emit(expectedSessionId);
      return { outcome: "confirmed" };
    },
  };

  const transferPort: TransferPort = {
    ...downloads,
    async getSnapshot(input) { activate(input.expectedSessionId); return snapshot(input.expectedSessionId); },
    subscribe(input) {
      activate(input.expectedSessionId);
      subscribers.add(input.onEvent);
      input.onEvent({ kind: "snapshot", ...snapshot(input.expectedSessionId) });
      return () => { subscribers.delete(input.onEvent); };
    },
    async enqueueDownload(input) {
      activate(input.expectedSessionId);
      const result = await downloads.enqueueDownload(input);
      activate(input.expectedSessionId);
      downloadTasks = result.snapshot.tasks;
      emit(input.expectedSessionId);
      return { ...result, snapshot: snapshot(input.expectedSessionId) };
    },
    async controlTask(input) {
      activate(input.expectedSessionId);
      if (input.transferIds.every((id) => !id.startsWith("preview-up-"))) {
        const result = await downloads.controlTask(input);
        activate(input.expectedSessionId);
        downloadTasks = result.snapshot.tasks;
        emit(input.expectedSessionId);
        return { ...result, snapshot: snapshot(input.expectedSessionId) };
      }
      let skippedCount = 0;
      for (const id of input.transferIds) {
        const task = tasks.get(id);
        if (!task) { skippedCount++; continue; }
        if (input.action === "cancel" && task.state === "queued") tasks.delete(id);
        else if (input.action === "pause" && task.state === "queued") tasks.set(id, { ...task, state: "paused" });
        else if (input.action === "resume" && task.state === "paused") tasks.set(id, {
          ...task, state: "completed", transferredBytes: task.totalBytes ?? 0, completedAt: "2026-11-23T10:00:00Z",
        });
        else skippedCount++;
      }
      emit(input.expectedSessionId);
      return { skippedCount, snapshot: snapshot(input.expectedSessionId) };
    },
    async removeRecords(input) {
      activate(input.expectedSessionId);
      if (input.transferIds.every((id) => !id.startsWith("preview-up-"))) {
        const result = await downloads.removeRecords(input);
        activate(input.expectedSessionId);
        downloadTasks = result.snapshot.tasks;
        emit(input.expectedSessionId);
        return { ...result, snapshot: snapshot(input.expectedSessionId) };
      }
      for (const id of input.transferIds) tasks.delete(id);
      emit(input.expectedSessionId);
      return { snapshot: snapshot(input.expectedSessionId), failedFileDeletes: [], missingLocalFileNames: [] };
    },
  };
  return { transferPort, uploadPort };
}
