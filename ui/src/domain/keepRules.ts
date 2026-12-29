import type { DuplicateEntry, DuplicateFolder } from "./duplicates";
import { isCleanDuplicateName } from "./keepPolicy";
export const KEEP_RULES_MAX = 20;


export type KeepRuleKind =
  | "keepWork"
  | "keepFolder"
  | "keepOldest"
  | "keepNewest"
  | "keepDeepest"
  | "deleteRoot"
  | "deleteSingle"
  | "deleteFolder"
  | "deleteCopyName";

export interface KeepRuleFolder {
  id: string;
  name: string;
}

export interface KeepRule {
  kind: KeepRuleKind;
  folder?: KeepRuleFolder | null;
}

export type KeepReason =
  | { kind: "keepWork" }
  | { kind: "keepFolder"; folderName: string }
  | { kind: "keepOldest" }
  | { kind: "keepNewest" }
  | { kind: "keepDeepest" }
  | { kind: "deleteRoot" }
  | { kind: "deleteSingle" }
  | { kind: "deleteFolder"; folderName: string }
  | { kind: "deleteCopyName" };

export interface KeepSelection {
  keepIds: string[];
  deleteIds: string[];
  protectedCount: number;
  needsManualChoice: boolean;
  reasons: Record<string, KeepReason>;
}

export interface KeepFolderContext {
  folders: ReadonlyMap<string, DuplicateFolder>;
  chains: ReadonlyMap<string, readonly string[]>;
  depths: ReadonlyMap<string, number>;
}

export const DEFAULT_KEEP_RULES: readonly KeepRule[] = Object.freeze([
  { kind: "keepWork" },
  { kind: "deleteRoot" },
  { kind: "deleteSingle" },
  { kind: "deleteCopyName" },
]);

export const EMPTY_KEEP_FOLDER_CONTEXT: KeepFolderContext = {
  folders: new Map(),
  chains: new Map(),
  depths: new Map(),
};

export const isFolderRuleKind = (kind: KeepRuleKind) =>
  kind === "keepFolder" || kind === "deleteFolder";

export const cloneKeepRules = (rules: readonly KeepRule[]): KeepRule[] =>
  rules.map((rule) => ({
    kind: rule.kind,
    ...(rule.folder ? { folder: { ...rule.folder } } : {}),
  }));

export const defaultKeepRules = () => cloneKeepRules(DEFAULT_KEEP_RULES);

export function buildKeepFolderContext(folders: readonly DuplicateFolder[]): KeepFolderContext {
  const byId = new Map(folders.map((folder) => [folder.id, folder]));
  const chains = new Map<string, readonly string[]>();
  const depths = new Map<string, number>();
  const chainOf = (id: string, active: Set<string>): readonly string[] => {
    const cached = chains.get(id);
    if (cached) return cached;
    if (active.has(id)) return [id];
    active.add(id);
    const parent = byId.get(id)?.parentId;
    const chain = parent ? [id, ...chainOf(parent, active).filter((part) => part !== id)] : [id];
    active.delete(id);
    chains.set(id, chain);
    depths.set(id, chain.length);
    return chain;
  };
  for (const folder of folders) chainOf(folder.id, new Set());
  return { folders: byId, chains, depths };
}

export interface KeepRuleEvaluation {
  candidates: readonly DuplicateEntry[];
  reasons: Record<string, KeepReason>;
  decidedBy?: KeepReason;
}

const protectedEntry = (entry: DuplicateEntry) => entry.starred || entry.inCollections > 0;

const entryChain = (entry: DuplicateEntry, context: KeepFolderContext): readonly string[] =>
  entry.parentId ? context.chains.get(entry.parentId) ?? [entry.parentId] : [];

const entryDepth = (entry: DuplicateEntry, context: KeepFolderContext) =>
  entry.parentId ? context.depths.get(entry.parentId) ?? 1 : 0;

const inFolder = (
  entry: DuplicateEntry,
  folderId: string,
  context: KeepFolderContext,
) => Boolean(entry.parentId && entryChain(entry, context).includes(folderId));

const isWorkEntry = (entry: DuplicateEntry, context: KeepFolderContext) =>
  entryChain(entry, context).some((id) => context.folders.get(id)?.isWork === true);

const isSingleEntry = (entry: DuplicateEntry, context: KeepFolderContext) =>
  entry.parentId !== null && context.folders.get(entry.parentId)?.singleFile === true;


const timestamp = (value: string | null) => {
  if (value === null) return null;
  const parsed = Date.parse(value);
  return Number.isNaN(parsed) ? null : parsed;
};

export const compareOldest = (a: DuplicateEntry, b: DuplicateEntry) => {
  const left = timestamp(a.createdAt);
  const right = timestamp(b.createdAt);
  if (left === null && right !== null) return 1;
  if (left !== null && right === null) return -1;
  if (left !== null && right !== null && left !== right) return left - right;
  return a.id.localeCompare(b.id);
};

const compareNewest = (a: DuplicateEntry, b: DuplicateEntry) => {
  const left = timestamp(a.createdAt);
  const right = timestamp(b.createdAt);
  if (left === null && right !== null) return 1;
  if (left !== null && right === null) return -1;
  if (left !== null && right !== null && left !== right) return right - left;
  return a.id.localeCompare(b.id);
};

/** The first of the order; one pass instead of a sort, for thousands of groups. */
const firstBy = (entries: readonly DuplicateEntry[], compare: (a: DuplicateEntry, b: DuplicateEntry) => number) =>
  entries.reduce((first, entry) => (compare(entry, first) < 0 ? entry : first));

const keptReason = (rule: KeepRule): KeepReason | undefined => {
  switch (rule.kind) {
    case "keepWork": return { kind: "keepWork" };
    case "keepFolder": return rule.folder ? { kind: "keepFolder", folderName: rule.folder.name } : undefined;
    case "keepOldest": return { kind: "keepOldest" };
    case "keepNewest": return { kind: "keepNewest" };
    case "keepDeepest": return { kind: "keepDeepest" };
    default: return undefined;
  }
};

const deletedReason = (rule: KeepRule): KeepReason => {
  switch (rule.kind) {
    case "deleteFolder": return { kind: "deleteFolder", folderName: rule.folder?.name ?? "" };
    case "deleteSingle": return { kind: "deleteSingle" };
    case "deleteCopyName": return { kind: "deleteCopyName" };
    default: return { kind: "deleteRoot" };
  }
};

const applyKeepRule = (
  candidates: readonly DuplicateEntry[],
  rule: KeepRule,
  context: KeepFolderContext,
): readonly DuplicateEntry[] => {
  const folderId = rule.folder?.id ?? "";
  switch (rule.kind) {
    case "keepWork": {
      const matching = candidates.filter((entry) => isWorkEntry(entry, context));
      return matching.length > 0 && matching.length < candidates.length ? matching : candidates;
    }
    case "keepFolder": {
      const matching = candidates.filter((entry) => inFolder(entry, folderId, context));
      return matching.length > 0 && matching.length < candidates.length ? matching : candidates;
    }
    case "keepDeepest": {
      let deepest = 0;
      for (const entry of candidates) deepest = Math.max(deepest, entryDepth(entry, context));
      const matching = candidates.filter((entry) => entryDepth(entry, context) === deepest);
      return matching.length > 0 && matching.length < candidates.length ? matching : candidates;
    }
    case "keepOldest":
      return [firstBy(candidates, compareOldest)];
    case "keepNewest":
      return [firstBy(candidates, compareNewest)];
    default:
      return candidates;
  }
};

const applyDeleteRule = (
  candidates: readonly DuplicateEntry[],
  rule: KeepRule,
  context: KeepFolderContext,
  reasons: Record<string, KeepReason>,
): readonly DuplicateEntry[] => {
  const folderId = rule.folder?.id ?? "";
  const matched = (entry: DuplicateEntry) => {
    switch (rule.kind) {
      case "deleteRoot": return entry.parentId === null;
      case "deleteSingle": return isSingleEntry(entry, context);
      case "deleteFolder": return inFolder(entry, folderId, context);
      case "deleteCopyName": return !isCleanDuplicateName(entry.name);
      default: return false;
    }
  };
  const survivors = candidates.filter((entry) => !matched(entry));
  if (survivors.length === 0 || survivors.length === candidates.length) return candidates;
  const reason = deletedReason(rule);
  for (const entry of candidates) {
    if (matched(entry)) reasons[entry.id] = reason;
  }
  return survivors;
};

export function evaluateKeepRules(
  entries: readonly DuplicateEntry[],
  rules: readonly KeepRule[],
  context: KeepFolderContext = EMPTY_KEEP_FOLDER_CONTEXT,
): KeepRuleEvaluation {
  let candidates: readonly DuplicateEntry[] = [...entries];
  const reasons: Record<string, KeepReason> = {};
  let decidedBy: KeepReason | undefined;
  for (const rule of rules) {
    if (candidates.length <= 1) break;
    if (rule.kind.startsWith("keep")) {
      candidates = applyKeepRule(candidates, rule, context);
    } else {
      candidates = applyDeleteRule(candidates, rule, context, reasons);
    }
    if (candidates.length === 1) {
      if (rule.kind.startsWith("keep")) decidedBy = keptReason(rule);
      break;
    }
  }
  if (candidates.length <= 1) {
    return { candidates, reasons, decidedBy };
  }
  const oldest = firstBy(candidates, compareOldest);
  return {
    candidates: [oldest],
    reasons,
    decidedBy: { kind: "keepOldest" },
  };
}

// reuse-ignore: this evaluates rules; resolveGroupChoice adds manual selection state
export function selectKeepEntries(
  entries: readonly DuplicateEntry[],
  rules: readonly KeepRule[],
  context: KeepFolderContext = EMPTY_KEEP_FOLDER_CONTEXT,
): KeepSelection {
  if (entries.length <= 1) {
    return {
      keepIds: entries.map(({ id }) => id),
      deleteIds: [],
      protectedCount: 0,
      needsManualChoice: false,
      reasons: {},
    };
  }
  const protectedEntries = entries.filter(protectedEntry);
  if (protectedEntries.length >= 2) {
    return {
      keepIds: entries.map(({ id }) => id),
      deleteIds: [],
      protectedCount: protectedEntries.length,
      needsManualChoice: true,
      reasons: {},
    };
  }
  if (protectedEntries.length === 1) {
    const keep = protectedEntries[0]!;
    return {
      keepIds: [keep.id],
      deleteIds: entries.filter(({ id }) => id !== keep.id).map(({ id }) => id),
      protectedCount: 1,
      needsManualChoice: false,
      reasons: {},
    };
  }
  const evaluation = evaluateKeepRules(entries, rules, context);
  const kept = evaluation.candidates[0]!;
  const keepIds = [kept.id];
  const reasons = { ...evaluation.reasons };
  if (evaluation.decidedBy) reasons[kept.id] = evaluation.decidedBy;
  return {
    keepIds,
    deleteIds: entries.filter(({ id }) => id !== kept.id).map(({ id }) => id),
    protectedCount: 0,
    needsManualChoice: false,
    reasons,
  };
}
