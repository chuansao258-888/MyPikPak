import type { DuplicateEntry, KeepStrategy } from "./duplicates";

export interface KeepSelection { keepIds: string[]; deleteIds: string[]; protectedCount: number; needsManualChoice: boolean }

export interface GroupChoiceState {
  manualKeep?: readonly string[];
  leftOut: boolean;
}

export interface GroupChoicePlan {
  keepIds: string[];
  deleteIds: string[];
  boxState: GroupBoxState;
}

export type GroupBoxState = "unchecked" | "indeterminate" | "checked";

const cleanName = (name: string) => !/(?:\(\d+\)|副本|copy)/i.test(name);
const compareOldest = (a: DuplicateEntry, b: DuplicateEntry) => {
  if (a.createdAt === null && b.createdAt !== null) return 1;
  if (b.createdAt === null && a.createdAt !== null) return -1;
  if (a.createdAt !== null && b.createdAt !== null) {
    const order = Date.parse(a.createdAt) - Date.parse(b.createdAt);
    if (order) return order;
  }
  return a.id.localeCompare(b.id);
};

export function selectKeepEntries(
  entries: readonly DuplicateEntry[],
  strategy: KeepStrategy,
  preferredFolderId?: string | null,
): KeepSelection {
  if (entries.length <= 1) return { keepIds: entries.map(({ id }) => id), deleteIds: [], protectedCount: 0, needsManualChoice: false };
  const protectedEntries = entries.filter((entry) => entry.starred || entry.inCollections > 0);
  if (protectedEntries.length >= 2) {
    return { keepIds: entries.map(({ id }) => id), deleteIds: [], protectedCount: protectedEntries.length, needsManualChoice: true };
  }
  if (protectedEntries.length === 1) {
    const keep = protectedEntries[0]!;
    return { keepIds: [keep.id], deleteIds: entries.filter(({ id }) => id !== keep.id).map(({ id }) => id), protectedCount: 1, needsManualChoice: false };
  }
  const ordered = [...entries].sort((a, b) => {
    if (strategy === "newest") {
      if (a.createdAt === null && b.createdAt !== null) return 1;
      if (b.createdAt === null && a.createdAt !== null) return -1;
      if (a.createdAt !== null && b.createdAt !== null) {
        const order = Date.parse(b.createdAt) - Date.parse(a.createdAt);
        if (order) return order;
      }
      return a.id.localeCompare(b.id);
    }
    if (strategy === "shortest-path") return a.parentPath.length - b.parentPath.length || compareOldest(a, b);
    if (strategy === "preferred-folder") {
      const aPreferred = preferredFolderId !== undefined && a.parentId === preferredFolderId;
      const bPreferred = preferredFolderId !== undefined && b.parentId === preferredFolderId;
      return Number(bPreferred) - Number(aPreferred) || compareOldest(a, b);
    }
    if (strategy === "clean-name") return Number(cleanName(b.name)) - Number(cleanName(a.name)) || compareOldest(a, b);
    return compareOldest(a, b);
  });
  const keep = ordered[0]!;
  return { keepIds: [keep.id], deleteIds: entries.filter(({ id }) => id !== keep.id).map(({ id }) => id), protectedCount: 0, needsManualChoice: false };
}

const entryIds = (entries: readonly DuplicateEntry[]) => entries.map(({ id }) => id);

const validManualKeep = (
  entries: readonly DuplicateEntry[],
  manualKeep?: readonly string[],
): string[] | undefined => {
  if (!manualKeep?.length) return undefined;
  const ids = new Set(entryIds(entries));
  const valid = [...new Set(manualKeep)].filter((id) => ids.has(id));
  return valid.length > 0 ? valid : undefined;
};

const currentKeepIds = (
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  strategy: KeepStrategy,
  preferredFolderId?: string | null,
): string[] => {
  const manual = validManualKeep(entries, state.manualKeep);
  return manual ?? selectKeepEntries(entries, strategy, preferredFolderId).keepIds;
};

const planFromKeepIds = (
  entries: readonly DuplicateEntry[],
  keepIds: readonly string[],
  leftOut: boolean,
): GroupChoicePlan => {
  const keepSet = new Set(leftOut ? entryIds(entries) : keepIds);
  const deleteIds = entries.filter(({ id }) => !keepSet.has(id)).map(({ id }) => id);
  const boxState: GroupBoxState = leftOut || deleteIds.length === 0
    ? "unchecked"
    : deleteIds.length === entries.length - 1 ? "checked" : "indeterminate";
  return { keepIds: entries.filter(({ id }) => keepSet.has(id)).map(({ id }) => id), deleteIds, boxState };
};

export function resolveGroupChoice(
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  strategy: KeepStrategy,
  preferredFolderId?: string | null,
): GroupChoicePlan {
  const keepIds = state.leftOut ? entryIds(entries) : currentKeepIds(entries, state, strategy, preferredFolderId);
  return planFromKeepIds(entries, keepIds, state.leftOut);
}

export const groupBoxState = (
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  strategy: KeepStrategy,
  preferredFolderId?: string | null,
): GroupBoxState => resolveGroupChoice(entries, state, strategy, preferredFolderId).boxState;

const nextAvailableKeep = (
  entries: readonly DuplicateEntry[],
  excludedId: string,
  strategy: KeepStrategy,
  preferredFolderId?: string | null,
): string | undefined => {
  const candidates = entries.filter(({ id }) => id !== excludedId);
  const orderedIds = selectKeepEntries(candidates, strategy, preferredFolderId).keepIds;
  const protectedIds = new Set(candidates.filter((entry) => entry.starred || entry.inCollections > 0).map(({ id }) => id));
  return orderedIds.find((id) => protectedIds.has(id)) ?? orderedIds[0];
};

export function toggleCopy(
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  entryId: string,
  strategy: KeepStrategy,
  preferredFolderId?: string | null,
): GroupChoiceState {
  if (!entries.some(({ id }) => id === entryId)) return state;

  if (state.leftOut) {
    return { manualKeep: entryIds(entries).filter((id) => id !== entryId), leftOut: false };
  }

  const keepIds = currentKeepIds(entries, state, strategy, preferredFolderId);
  if (!keepIds.includes(entryId)) {
    const nextKeepIds = entryIds(entries).filter((id) => id === entryId || keepIds.includes(id));
    if (nextKeepIds.length === entries.length) {
      return { ...(state.manualKeep ? { manualKeep: keepIds } : {}), leftOut: true };
    }
    return { manualKeep: nextKeepIds, leftOut: false };
  }

  if (keepIds.length > 1) {
    return { manualKeep: keepIds.filter((id) => id !== entryId), leftOut: false };
  }

  const replacement = nextAvailableKeep(entries, entryId, strategy, preferredFolderId);
  return replacement
    ? { manualKeep: [replacement], leftOut: false }
    : { manualKeep: keepIds, leftOut: false };
}

export function toggleGroupBox(
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  checked: boolean,
): GroupChoiceState {
  if (!checked) return { ...state, leftOut: true };
  if (!state.leftOut) return { leftOut: false };
  const manual = validManualKeep(entries, state.manualKeep);
  return manual ? { manualKeep: manual, leftOut: false } : { leftOut: false };
}
