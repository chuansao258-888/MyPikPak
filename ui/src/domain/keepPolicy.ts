import type { DuplicateEntry } from "./duplicates";
import {
  EMPTY_KEEP_FOLDER_CONTEXT,
  selectKeepEntries,
  type KeepFolderContext,
  type KeepReason,
  type KeepRule,
} from "./keepRules";

const cleanName = (name: string) => !/(?:\(\d+\)|副本|copy)/i.test(name);
export function isCleanDuplicateName(name: string): boolean {
  return cleanName(name);
}


export interface GroupChoiceState {
  manualKeep?: readonly string[];
  leftOut: boolean;
}

export interface GroupChoicePlan {
  keepIds: string[];
  deleteIds: string[];
  boxState: GroupBoxState;
  reasons: Record<string, KeepReason>;
}

export type GroupBoxState = "unchecked" | "indeterminate" | "checked";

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
  rules: readonly KeepRule[],
  context: KeepFolderContext,
): { keepIds: string[]; reasons: Record<string, KeepReason> } => {
  const manual = validManualKeep(entries, state.manualKeep);
  if (manual) return { keepIds: manual, reasons: {} };
  const selection = selectKeepEntries(entries, rules, context);
  return { keepIds: selection.keepIds, reasons: selection.reasons };
};

const planFromKeepIds = (
  entries: readonly DuplicateEntry[],
  keepIds: readonly string[],
  leftOut: boolean,
  reasons: Record<string, KeepReason>,
): GroupChoicePlan => {
  const keepSet = new Set(leftOut ? entryIds(entries) : keepIds);
  const deleteIds = entries.filter(({ id }) => !keepSet.has(id)).map(({ id }) => id);
  const boxState: GroupBoxState = leftOut || deleteIds.length === 0
    ? "unchecked"
    : deleteIds.length === entries.length - 1 ? "checked" : "indeterminate";
  return {
    keepIds: entries.filter(({ id }) => keepSet.has(id)).map(({ id }) => id),
    deleteIds,
    boxState,
    reasons: leftOut ? {} : reasons,
  };
};

// reuse-ignore: puts the choice of the user on top of selectKeepEntries, which it calls
export function resolveGroupChoice(
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  rules: readonly KeepRule[],
  context: KeepFolderContext = EMPTY_KEEP_FOLDER_CONTEXT,
): GroupChoicePlan {
  if (state.leftOut) return planFromKeepIds(entries, entryIds(entries), true, {});
  const current = currentKeepIds(entries, state, rules, context);
  return planFromKeepIds(entries, current.keepIds, false, current.reasons);
}

export const groupBoxState = (
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  rules: readonly KeepRule[],
  context: KeepFolderContext = EMPTY_KEEP_FOLDER_CONTEXT,
): GroupBoxState => resolveGroupChoice(entries, state, rules, context).boxState;

const nextAvailableKeep = (
  entries: readonly DuplicateEntry[],
  excludedId: string,
  rules: readonly KeepRule[],
  context: KeepFolderContext,
): string | undefined => {
  const candidates = entries.filter(({ id }) => id !== excludedId);
  if (candidates.length === 0) return undefined;
  const selection = selectKeepEntries(candidates, rules, context);
  return selection.keepIds.find((id) => {
    const entry = candidates.find((candidate) => candidate.id === id);
    return entry !== undefined && (entry.starred || entry.inCollections > 0);
  }) ?? selection.keepIds[0];
};

// reuse-ignore: answers one click with a new choice; the rules stay in selectKeepEntries, which it calls
export function toggleCopy(
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  entryId: string,
  rules: readonly KeepRule[],
  context: KeepFolderContext = EMPTY_KEEP_FOLDER_CONTEXT,
): GroupChoiceState {
  if (!entries.some(({ id }) => id === entryId)) return state;

  if (state.leftOut) {
    return { manualKeep: entryIds(entries).filter((id) => id !== entryId), leftOut: false };
  }

  const keepIds = currentKeepIds(entries, state, rules, context).keepIds;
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

  const replacement = nextAvailableKeep(entries, entryId, rules, context);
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
