import type { DuplicateFolder, DuplicateGroup, DuplicateScope, DuplicatesPort } from "../../src/domain/duplicates";
import { cloneKeepRules, defaultKeepRules, type KeepRule } from "../../src/domain/keepRules";
import type { duplicatePreviewDriveFixtures } from "../fixtures/drive";

type Record = (typeof duplicatePreviewDriveFixtures)[number];

export function createSyntheticDuplicatesPort(
  inputRecords: readonly Record[],
  options?: { firstFindDelayMs?: number },
): DuplicatesPort {
  const firstFindDelayMs = options?.firstFindDelayMs && options.firstFindDelayMs > 0 ? options.firstFindDelayMs : 0;
  let firstFindPending = firstFindDelayMs > 0;
  const pendingFinds = new Map<string, () => void>();
  const sample = inputRecords[0];
  const records: readonly Record[] = sample ? [
    ...inputRecords,
    ...["root", "work"].map((location): Record => ({
      ...sample,
      parent: location === "root" ? null : "fixture-folder-travel",
      entry: {
        ...sample.entry,
        id: `preview-work-${location}`,
        name: `影库示例 ${location}.mp4`,
        starred: false,
        contentHash: "preview-work-gcid-duplicate",
      },
    })),
  ] : inputRecords;
  const trashed = new Set<string>();
  const memberships = new Map<string, string[]>();
  const byId = new Map(records.map((record) => [record.entry.id, record]));
  let rules = defaultKeepRules();
  const groups = (scope: DuplicateScope, minSizeBytes: number, categories: readonly string[] = []): DuplicateGroup[] => {
    const inScope = (record: Record) => scope.kind === "all"
      || (scope.kind === "entries" ? scope.ids.includes(record.entry.id) : record.parent === scope.id || (scope.recursive && record.parent === "fixture-folder-travel" && scope.id === "fixture-folder-travel"));
    const grouped = new Map<string, DuplicateGroup>();
    for (const record of records) {
      const entry = record.entry as Record["entry"] & { contentHash?: string };
      if (!inScope(record) || trashed.has(entry.id) || !entry.contentHash || (entry.sizeBytes ?? 0) < minSizeBytes || !categories.includes(entry.category) && categories.length > 0) continue;
      const group = grouped.get(entry.contentHash) ?? { contentHash: entry.contentHash, sizeBytes: entry.sizeBytes ?? 0, entries: [] };
      group.entries.push({ id: entry.id, parentId: record.parent, name: entry.name, parentPath: record.parent ? "旅行照片" : "", modifiedAt: entry.modifiedAt, createdAt: entry.modifiedAt, starred: entry.id === "duplicate-a" ? false : entry.starred, inCollections: memberships.get(entry.id)?.length ?? 0 });
      grouped.set(entry.contentHash, group);
    }
    return [...grouped.values()].filter((group) => group.entries.length > 1).sort((a, b) => b.sizeBytes * (b.entries.length - 1) - a.sizeBytes * (a.entries.length - 1));
  };
  const folders = (groups: readonly DuplicateGroup[]): DuplicateFolder[] => {
    const parentIds = [...new Set(groups.flatMap((group) => group.entries.flatMap((entry) => entry.parentId ? [entry.parentId] : [])))];
    return parentIds.map((id) => {
      const children = records.filter((record) => record.parent === id);
      return {
        id,
        parentId: null,
        isWork: id === "fixture-folder-travel",
        singleFile: children.length === 1 && children[0]?.entry.kind === "file",
      };
    });
  };
  return {
    async find(input) {
      if (firstFindPending) {
        const searchId = input.searchId ?? "";
        await new Promise<void>((resolve, reject) => {
          const timer = window.setTimeout(() => {
            pendingFinds.delete(searchId);
            firstFindPending = false;
            resolve();
          }, firstFindDelayMs);
          pendingFinds.set(searchId, () => {
            window.clearTimeout(timer);
            pendingFinds.delete(searchId);
            reject({ code: "cancelled", messageKey: "auth.cancelled", retry: "none" });
          });
        });
      }
      const found = groups(input.scope, input.minSizeBytes, input.categories);
      return {
        generation: 1,
        coverage: { files: records.length, filesWithHash: records.length, building: false },
        groups: found,
        folders: folders(found),
      };
    },
    async cancel(input) {
      const stop = pendingFinds.get(input.searchId);
      if (stop) {
        stop();
        // Wait one macrotask so a StrictMode remount shares the held first find,
        // while a user's subsequent retry starts fresh.
        window.setTimeout(() => {
          if (pendingFinds.size === 0) firstFindPending = false;
        }, 0);
      }
      return null;
    },
    async verify(input) { return input.entryIds.map((entryId) => {
      const record = byId.get(entryId);
      const entry = record?.entry as Record["entry"] & { contentHash?: string } | undefined;
      return { entryId, exists: Boolean(entry && !trashed.has(entryId)), trashed: trashed.has(entryId), unverified: false, contentHash: entry?.contentHash ?? null, sizeBytes: entry?.sizeBytes ?? null };
    }); },
    async entryMemberships(input) { return input.entryIds.map((entryId) => ({ entryId, collectionIds: memberships.get(entryId) ?? [] })); },
    async listCollectionIds() { return ["preview-collection"]; },
    async setMemberships(input) { for (const id of input.entryIds) memberships.set(id, [...new Set([...(memberships.get(id) ?? []).filter((item) => !input.removeCollectionIds.includes(item)), ...input.addCollectionIds])]); return null; },
    async moveToTrash(input) { return input.entryIds.map((entryId) => { trashed.add(entryId); return { entryId, name: byId.get(entryId)?.entry.name ?? entryId, outcome: "succeeded" as const }; }); },
    async restore(input) { input.entryIds.forEach((entryId) => trashed.delete(entryId)); return { status: "restored", results: input.entryIds.map((entryId) => ({ entryId, outcome: "succeeded" as const })) }; },
    async reconcileMutation() { return { results: [] }; },
    async keepRules() { return cloneKeepRules(rules); },
    async setKeepRules(input) { rules = cloneKeepRules(input.rules as readonly KeepRule[]); return cloneKeepRules(rules); },
  };
}
