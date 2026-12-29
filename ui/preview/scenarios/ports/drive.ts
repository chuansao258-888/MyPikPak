import type { DriveListInput, DriveListOutput, DrivePort, FolderDisplayMode, LocalPin } from "../../../src/features/files";
import { directoryEntries, entryDetails } from "../../fixtures/drive";
import { makeSyntheticSvgUrl } from "../viewer";
import { createDriveFaultState, detailFaultAnswer, facetFaultAnswer, folderFaultAnswer, savePersistedDisplayModes } from "../driveFaults";
import type { PreviewPortsOptions } from "./types";

function wait(ms: number): Promise<void> { return new Promise((resolve) => setTimeout(resolve, ms)); }

export function createSyntheticDrivePort(
  options: PreviewPortsOptions, accountFor: (expectedSessionId: string) => string,
  records: NonNullable<Parameters<typeof directoryEntries>[3]>, displayModes: Map<string, FolderDisplayMode[]>,
  changeSubscribers: Set<(event: { accountScope: string; parents: (string | null)[]; facets: never[] }) => void>,
  driveSession: { current: string }, faultState: ReturnType<typeof createDriveFaultState>,
  readDisplayModes: (key: string) => FolderDisplayMode[], baseDelay: number,
  thumbnailUrl?: (entryId: string) => string | undefined,
): DrivePort {
  const notFound = { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };
  const pinsByAccount = new Map<string, LocalPin[]>();
  const defaultPinMarks = new Map<string, Set<string>>();
  const cinemaReconciled = new Map<string, number>();
  const drivePort: DrivePort = {
    async listPins(input) { return [...(pinsByAccount.get(accountFor(input.expectedSessionId)) ?? [])]; },
    async applyDefaultPins(input) {
      const account = accountFor(input.expectedSessionId);
      const marked = defaultPinMarks.get(account) ?? new Set<string>();
      defaultPinMarks.set(account, marked);
      const pins = [...(pinsByAccount.get(account) ?? [])];
      const anchor = pins.length > 0
        ? Math.min(...pins.map((pin) => pin.pinnedAt ?? 0))
        : Date.now();
      let changed = false;
      let inserted = 0;
      for (const name of ["Pack From Shared", "My Pack"]) {
        if (marked.has(name)) continue;
        const match = records.find((record) =>
          record.account === account
          && record.parent === null
          && record.entry.kind === "folder"
          && record.entry.name === name);
        if (!match) continue;
        marked.add(name);
        if (pins.some((pin) => pin.entryId === match.entry.id)) continue;
        inserted += 1;
        pins.push({
          entryId: match.entry.id,
          parentId: null,
          name,
          entryKind: "folder",
          category: "folder",
          pinnedAt: anchor - inserted,
        });
        changed = true;
      }
      if (changed) pinsByAccount.set(account, pins);
      return { changed, pending: marked.size < 2 };
    },
    async pinEntry(input) {
      const account = accountFor(input.expectedSessionId);
      pinsByAccount.set(account, [input.pin, ...(pinsByAccount.get(account) ?? []).filter((pin) => pin.entryId !== input.pin.entryId)]);
    },
    async unpinEntry(input) {
      const account = accountFor(input.expectedSessionId);
      pinsByAccount.set(account, (pinsByAccount.get(account) ?? []).filter((pin) => pin.entryId !== input.entryId));
    },
    async listDirectory(input: DriveListInput): Promise<DriveListOutput> {
      driveSession.current = input.expectedSessionId;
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
      if (options.scenario === "col3-cinema" && input.parentId?.startsWith("col3-")) {
        const key = `${account}:${input.parentId}`;
        const last = cinemaReconciled.get(key);
        if (input.localOnly || (last !== undefined && Date.now() - last < 30_000)) return { items: entries, nextCursor: null };
        if (input.cursor === "lr1:preview") {
          // The scripted provider emits a continuation for each full batch,
          // including an empty terminal page at the 600-entry boundary.
          let start = 0;
          let cursor: number | null = null;
          for (;;) {
            const limit = cursor === null ? 100 : 500;
            const page = entries.slice(start, start + limit);
            options.driveTest?.cinemaRemotePages?.push({ parentId: input.parentId, cursor, itemCount: page.length });
            if (page.length < limit) break;
            start += limit;
            cursor = start;
          }
          cinemaReconciled.set(key, Date.now());
          return { items: entries, nextCursor: null };
        }
        return { items: entries.slice(0, 100), nextCursor: "lr1:preview" };
      }
      const width = options.scenario === "showcase" ? 40 : input.parentId === "fixture-folder-travel" ? 4 : input.parentId === "fixture-folder-dup" ? 1 : 8;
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
      options.driveTest?.thumbnailCalls?.push(...input.entries.map((entry) => input.size ? { ...entry, size: input.size } : entry));
      const hueOf = (id: string) => [...id].reduce((sum, ch) => (sum * 31 + ch.charCodeAt(0)) % 360, 7);
      return input.entries.map(({ entryId }) => {
        const image = thumbnailUrl?.(entryId);
        if (image) return { entryId, url: image };
        // LUR2-1: the library's cover-ratio fixtures — work 40 is landscape
        // (800×538) and work 39 is portrait (420×600), at every requested size.
        const libraryCover = options.scenario === "library" ? /^lib-work-(\d+)-cover$/.exec(entryId) : null;
        const librarySize = libraryCover
          ? libraryCover[1] === "40" ? { width: 800, height: 538 }
            : libraryCover[1] === "39" ? { width: 420, height: 600 }
              : null
          : null;
        if (librarySize) return { entryId, url: makeSyntheticSvgUrl("", librarySize.width, librarySize.height, hueOf(entryId)) };
        if (input.size === "large") return { entryId, url: makeSyntheticSvgUrl("", 960, 540, hueOf(entryId)) };
        const cinemaCover = options.scenario === "col3-cinema" ? /^col3-work-(\d+)-cover$/.exec(entryId) : null;
        const url = cinemaCover
          ? makeSyntheticSvgUrl("", 240, 360, (184 + Number(cinemaCover[1]) * 137) % 360)
          : makeSyntheticSvgUrl("", 320, 200, hueOf(entryId));
        return { entryId, url: entryId === "thumb-fail" ? "invalid://broken" : url };
      });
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
      driveSession.current = input.expectedSessionId;
      changeSubscribers.add(onEvent);
      return () => changeSubscribers.delete(onEvent);
    },
  };
  if (options.scenario === "m7a" || options.scenario === "m7b" || options.scenario === "brn" || options.scenario === "showcase" || options.facetFail || options.facetPaging === "contract") {
    // M7a only: facet nav must stay hidden in every other golden scenario.
    if (options.facetSnapshotImmediate) {
      drivePort.readFacetSnapshot = async (input) => {
        const account = accountFor(input.expectedSessionId);
        const entries = records
          .filter((record) => record.account === account)
          .filter((record) => input.facet !== "starred" || record.entry.starred)
          .map((record) => record.entry)
          .sort((a, b) => (b.modifiedAt ?? "").localeCompare(a.modifiedAt ?? ""));
        const width = 8;
        return {
          items: entries.slice(0, width).map((entry) => ({ ...entry })),
          nextCursor: entries.length > width ? String(width) : null,
        };
      };
    }
    drivePort.listFacet = async (input) => {
      await wait(options.facetListDelayMs ?? baseDelay);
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
  if (options.scenario === "showcase") {
    drivePort.listPins = async (input) => {
      accountFor(input.expectedSessionId);
      return [{ entryId: "showcase-documentaries", parentId: null, name: "纪录片", entryKind: "folder", category: "folder", pinnedAt: 1797064800000 }];
    };
  }
  return drivePort;
}
