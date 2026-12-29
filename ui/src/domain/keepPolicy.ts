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


export interface ManualChoice {
  trashIds: readonly string[];
  keepNone: boolean;
}

export interface GroupChoiceState {
  manual?: ManualChoice;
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

// reuse-ignore: filters stored manual trash ids against present entries; rules stay in selectKeepEntries
const validManualTrash = (
  entries: readonly DuplicateEntry[],
  manual?: ManualChoice,
): string[] | undefined => {
  if (!manual?.trashIds.length) return undefined;
  const ids = new Set(entryIds(entries));
  const valid = [...new Set(manual.trashIds)].filter((id) => ids.has(id));
  if (valid.length === 0) return undefined;
  // When a previously kept copy vanished and every remaining copy was ticked before, let the rules choose again.
  if (valid.length === entries.length && !manual.keepNone) return undefined;
  return valid;
};

const currentChoice = (
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  rules: readonly KeepRule[],
  context: KeepFolderContext,
): { deleteIds: string[]; reasons: Record<string, KeepReason> } => {
  const manualTrash = validManualTrash(entries, state.manual);
  if (manualTrash) return { deleteIds: manualTrash, reasons: {} };
  const selection = selectKeepEntries(entries, rules, context);
  return { deleteIds: selection.deleteIds, reasons: selection.reasons };
};

const planFromDeleteIds = (
  entries: readonly DuplicateEntry[],
  deleteIds: readonly string[],
  leftOut: boolean,
  reasons: Record<string, KeepReason>,
): GroupChoicePlan => {
  const deleteSet = new Set(leftOut ? [] : deleteIds);
  const resolvedDeleteIds = entries.filter(({ id }) => deleteSet.has(id)).map(({ id }) => id);
  const keepIds = entries.filter(({ id }) => !deleteSet.has(id)).map(({ id }) => id);
  const boxState: GroupBoxState = leftOut || resolvedDeleteIds.length === 0
    ? "unchecked"
    : resolvedDeleteIds.length >= entries.length - 1 ? "checked" : "indeterminate";
  return {
    keepIds,
    deleteIds: resolvedDeleteIds,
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
  if (state.leftOut) return planFromDeleteIds(entries, [], true, {});
  const current = currentChoice(entries, state, rules, context);
  return planFromDeleteIds(entries, current.deleteIds, false, current.reasons);
}

export const groupBoxState = (
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  rules: readonly KeepRule[],
  context: KeepFolderContext = EMPTY_KEEP_FOLDER_CONTEXT,
): GroupBoxState => resolveGroupChoice(entries, state, rules, context).boxState;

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
    return { manual: { trashIds: [entryId], keepNone: entries.length === 1 }, leftOut: false };
  }

  const deleteIds = currentChoice(entries, state, rules, context).deleteIds;
  if (deleteIds.includes(entryId)) {
    const nextTrashIds = deleteIds.filter((id) => id !== entryId);
    if (nextTrashIds.length === 0) {
      return { ...(state.manual ? { manual: state.manual } : {}), leftOut: true };
    }
    return { manual: { trashIds: nextTrashIds, keepNone: false }, leftOut: false };
  }

  const nextTrashIds = entryIds(entries).filter((id) => id === entryId || deleteIds.includes(id));
  return {
    manual: { trashIds: nextTrashIds, keepNone: nextTrashIds.length === entries.length },
    leftOut: false,
  };
}

export function toggleGroupBox(
  entries: readonly DuplicateEntry[],
  state: GroupChoiceState,
  checked: boolean,
): GroupChoiceState {
  if (!checked) return { ...state, leftOut: true };
  if (!state.leftOut) return { leftOut: false };
  const manualTrash = state.manual?.keepNone ? undefined : validManualTrash(entries, state.manual);
  return manualTrash
    ? { manual: { trashIds: manualTrash, keepNone: false }, leftOut: false }
    : { leftOut: false };
}
