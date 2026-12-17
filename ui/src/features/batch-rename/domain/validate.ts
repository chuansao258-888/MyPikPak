/** BRN-05: pure validation and conflict checks. No React, no IPC. */
import { zhCN } from "../../../locales/zh-CN";
import type { BatchRenameEntry } from "../../../domain/batchRename";

export interface SiblingLookup {
  parentId: string | null;
  siblingNames: string[];
}

export interface DraftRowInput {
  entry: BatchRenameEntry;
  originalName: string;
  newName: string;
  parentId?: string | null;
}

export type DraftRowStatus = "unchanged" | "ready" | "error";

export interface ValidatedRow extends DraftRowInput {
  status: DraftRowStatus;
  /** Blocking reason. */
  error?: string;
  /** Non-blocking warning (case-only conflict or unavailable sibling lookup). */
  warning?: string;
}

export interface BatchValidation {
  rows: ValidatedRow[];
  errorCount: number;
  warningCount: number;
  readyCount: number;
  /** The sibling index could not be read: warn, never block. */
  indexUnavailable: boolean;
}

const CONTROL_OR_SEPARATOR = /[\u0000-\u001f\u007f/\\]/;
const CASE_ONLY_SAME = (left: string, right: string) =>
  left !== right && left.toLowerCase() === right.toLowerCase();

/** BRN-05 name rules (the 255-character limit is left to the server). */
export function validateNewName(name: string): string | null {
  if (name.trim().length === 0) return zhCN.batchRename.nameEmpty;
  if (name === "." || name === "..") return zhCN.batchRename.nameDotReserved;
  if (CONTROL_OR_SEPARATOR.test(name)) return zhCN.batchRename.nameInvalidChars;
  return null;
}

function parentKey(row: DraftRowInput, siblings: Map<string, SiblingLookup> | null): string | null {
  const indexed = siblings?.get(row.entry.id);
  const parentId = indexed ? indexed.parentId : row.parentId;
  if (parentId === undefined) return null;
  return parentId === null ? "__root__" : `p:${parentId}`;
}

export function validateBatch(
  rows: readonly DraftRowInput[],
  siblings: Map<string, SiblingLookup> | null,
  lookupPending = false,
): BatchValidation {
  // Exact duplicate names within the same known parent block the whole group.
  const namesByParent = new Map<string, string[]>();
  for (const row of rows) {
    if (row.newName === row.originalName) continue;
    const key = parentKey(row, siblings);
    if (key === null) continue;
    const list = namesByParent.get(key) ?? [];
    list.push(row.newName);
    namesByParent.set(key, list);
  }
  const duplicateNames = new Map<string, Set<string>>();
  for (const [key, names] of namesByParent) {
    const seen = new Map<string, number>();
    for (const name of names) seen.set(name, (seen.get(name) ?? 0) + 1);
    duplicateNames.set(key, new Set([...seen].filter(([, count]) => count > 1).map(([name]) => name)));
  }

  let errorCount = 0;
  let warningCount = 0;
  let readyCount = 0;
  const validated: ValidatedRow[] = rows.map((row) => {
    if (row.newName === row.originalName) {
      return { ...row, status: "unchanged" };
    }
    const forbidden = validateNewName(row.newName);
    if (forbidden) {
      errorCount += 1;
      return { ...row, status: "error", error: forbidden };
    }
    const key = parentKey(row, siblings);
    if (key !== null && duplicateNames.get(key)?.has(row.newName)) {
      errorCount += 1;
      return { ...row, status: "error", error: zhCN.batchRename.errorDuplicateBatch };
    }
    const indexed = siblings?.get(row.entry.id);
    if (!indexed && !lookupPending) {
      warningCount += 1;
      readyCount += 1;
      return { ...row, status: "ready", warning: zhCN.batchRename.warningSiblingUnavailable };
    }
    if (indexed && indexed.siblingNames.includes(row.newName)) {
      errorCount += 1;
      return { ...row, status: "error", error: zhCN.batchRename.errorDuplicateExisting };
    }
    const caseOnly = indexed?.siblingNames.some((name) => CASE_ONLY_SAME(name, row.newName)) ?? false;
    if (caseOnly) {
      warningCount += 1;
      readyCount += 1;
      return { ...row, status: "ready", warning: zhCN.batchRename.warningCaseOnly };
    }
    readyCount += 1;
    return { ...row, status: "ready" };
  });

  const indexUnavailable = !lookupPending && rows.some((row) => !siblings?.has(row.entry.id));
  return { rows: validated, errorCount, warningCount, readyCount, indexUnavailable };
}
