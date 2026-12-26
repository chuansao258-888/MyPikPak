import {
  ORGANIZE_PLAN_PAGE_LIMIT,
  type LibraryOrganizePort,
  type OrganizeCounts,
  type OrganizeEntry,
  type OrganizeIssue,
  type OrganizeProgress,
  type OrganizeRow,
  type OrganizeRun,
  type OrganizeStatus,
  type OrganizeUndoResult,
} from "../../src/domain/library";

export type SyntheticOrganizeMode = "failed" | "rate-limited" | "undo-left" | "start-fail" | "notice";

export interface SyntheticOrganizeOptions {
  organizeStepDelayMs?: number;
  organizeGroups?: number;
  organizeMode?: SyntheticOrganizeMode;
}

const STATUS_LIST_LIMIT = 200;
const RATE_LIMIT_WAIT_MS = 6_000;
const DEFAULT_GROUPS = 12;

const pad = (value: number, width: number) => String(value).padStart(width, "0");

function seedRows(groups: number, destinationId: string, allTogether: boolean): OrganizeRow[] {
  const rows: OrganizeRow[] = [];
  for (let i = 0; i < groups; i += 1) {
    // The numbers from DEMO-901 on are the ones that are not handled.
    const number = `DEMO-${pad(groups > 900 ? 1001 + i : i + 1, 3)}`;
    const title = `${number} 示例作品${i + 1}`;
    const key = { family: "demo", number };
    const video = (suffix: string): OrganizeEntry => ({
      entryId: `${number}-video${suffix}`, parentId: "lib-root-a", name: `(示例)(${number})示例作品${i + 1}${suffix}.wmv`, kind: "video", sizeBytes: 900_000_000 + i,
    });
    const unit: OrganizeEntry = { entryId: `${number}-unit`, parentId: "lib-root-b", name: `${number}.示例作品${i + 1}.示例女優`, kind: "unit", sizeBytes: null };
    if (i % 3 === 2) {
      rows.push({ rowId: `${key.family}|${key.number}`, key, decision: "own_folder", ticked: true, targetFolderName: title, entries: [video("")], unitId: null });
    } else if (i % 3 === 1) {
      rows.push({ rowId: `${key.family}|${key.number}`, key, decision: "pair", ticked: true, unitId: unit.entryId, targetFolderName: unit.name, entries: [video("-cd1"), video("-cd2"), unit] });
    } else {
      rows.push({ rowId: `${key.family}|${key.number}`, key, decision: "pair", ticked: true, unitId: unit.entryId, targetFolderName: unit.name, entries: [video(""), unit] });
    }
  }
  const left = (number: string, reason: string, entries: OrganizeEntry[]): OrganizeRow => ({
    rowId: `demo|${number}`, key: { family: "demo", number }, decision: "left_out", reason, ticked: false, entries,
  });
  const unitEntry = (number: string, suffix: string): OrganizeEntry => ({ entryId: `${number}-unit${suffix}`, parentId: "lib-root-b", name: `${number}.示例作品.示例女優${suffix}`, kind: "unit", sizeBytes: null });
  const videoEntry = (number: string, suffix: string): OrganizeEntry => ({ entryId: `${number}-video${suffix}`, parentId: "lib-root-a", name: `(示例)(${number})示例作品${suffix}.wmv`, kind: "video", sizeBytes: 800_000_000 });
  rows.push(left("DEMO-901", "several_units", [unitEntry("DEMO-901", "A"), unitEntry("DEMO-901", "B"), videoEntry("DEMO-901", "")]));
  rows.push(left("DEMO-902", "several_videos_not_parts", [videoEntry("DEMO-902", "A"), videoEntry("DEMO-902", "B"), unitEntry("DEMO-902", "")]));
  rows.push(left("DEMO-903", "name_taken", [videoEntry("DEMO-903", ""), unitEntry("DEMO-903", "")]));
  rows.push(left("DEMO-904", "loose_without_video", [{ entryId: "DEMO-904-pic", parentId: "lib-root-a", name: "DEMO-904 图片.jpg", kind: "picture", sizeBytes: 500_000 }]));
  rows.push(left("DEMO-905", "incomplete_index", [videoEntry("DEMO-905", "")]));
  if (allTogether) {
    rows.push({ rowId: "demo|DEMO-906", key: { family: "demo", number: "DEMO-906" }, decision: "move_only", ticked: true, unitId: "DEMO-906-unit", targetFolderName: "DEMO-906.示例作品.示例女優", entries: [unitEntry("DEMO-906", "")] });
  } else {
    rows.push(left("DEMO-906", "not_all_together", [unitEntry("DEMO-906", "")]));
  }
  for (const [index, better] of [[1, true], [2, false]] as const) {
    const number = `DEMO-91${index}`;
    rows.push({
      rowId: `demo|${number}`, key: { family: "demo", number }, decision: "left_out", reason: "same_number_different_name",
      ticked: false, shape: "pair", unitId: `${number}-unit`, targetFolderName: `${number}.另一个标题.另一个女優`,
      entries: [videoEntry(number, ""), unitEntry(number, "")],
      mismatch: {
        unitName: `${number}.另一个标题.另一个女優`,
        looseName: `(示例)(${number})完全不同的标题.wmv`,
        better: better ? { family: "demo", number: `DEMO-${pad(920 + index, 3)}` } : null,
      },
    });
  }
  void destinationId;
  return rows;
}

interface JournalEntry {
  groupKey: string;
  entryId: string;
  name: string;
  parentBefore: string;
  intendedParent: string;
  outcome: "planned" | "pending" | "moved" | "failed" | "unknown" | "skipped_changed" | "skipped_unfinished" | "left" | "undone";
  madeFolder: string | null;
  isFolderCreate: boolean;
  undoLeftReason: string | null;
}

const MOVED = new Set(["moved", "pending", "unknown"]);
const SKIPPED = new Set(["skipped_changed", "skipped_unfinished", "left"]);

function groupsOf(entries: JournalEntry[]): JournalEntry[][] {
  const groups = new Map<string, JournalEntry[]>();
  for (const entry of entries) {
    const group = groups.get(entry.groupKey);
    if (group) group.push(entry);
    else groups.set(entry.groupKey, [entry]);
  }
  return [...groups.values()];
}

type GroupEnd = "failed" | "unknown" | "skipped_changed" | "skipped_unfinished" | "left";

/** The wire shape of an issue: two outcomes, the rest is told by the reason. */
const ISSUE_OF: Record<GroupEnd, Pick<OrganizeIssue, "outcome" | "reason">> = {
  failed: { outcome: "failed", reason: "failed" },
  unknown: { outcome: "failed", reason: "outcome_unknown" },
  skipped_changed: { outcome: "skipped", reason: "changed" },
  skipped_unfinished: { outcome: "skipped", reason: "unfinished_write" },
  left: { outcome: "skipped", reason: "left" },
};

/** LIB-B52: how a group ended a forward run; null while it is not done. */
function groupEnd(group: JournalEntry[]): GroupEnd | "moved" | null {
  if (group.some((entry) => entry.outcome === "planned" || entry.outcome === "pending")) return null;
  const bad = group.find((entry) => entry.outcome === "failed" || entry.outcome === "unknown")
    ?? group.find((entry) => SKIPPED.has(entry.outcome));
  return bad ? bad.outcome as GroupEnd : "moved";
}

function countsOf(entries: JournalEntry[], undo: boolean): OrganizeCounts {
  const groups = groupsOf(entries);
  if (undo) {
    const touched = groups.filter((group) => group.some((entry) => MOVED.has(entry.outcome) || entry.outcome === "undone"));
    const failed = touched.filter((group) => group.some((entry) => entry.undoLeftReason !== null)).length;
    const back = touched.filter((group) => group.every((entry) => !MOVED.has(entry.outcome))).length;
    return { total: touched.length, done: back, moved: 0, skipped: 0, failed };
  }
  const ends = groups.map(groupEnd).filter((end) => end !== null);
  const moved = ends.filter((end) => end === "moved").length;
  const failed = ends.filter((end) => end === "failed" || end === "unknown").length;
  return { total: groups.length, done: ends.length, moved, skipped: ends.length - moved - failed, failed };
}

function issuesOf(entries: JournalEntry[]): OrganizeIssue[] {
  const issues: OrganizeIssue[] = [];
  for (const group of groupsOf(entries)) {
    const end = groupEnd(group);
    if (end === null || end === "moved") continue;
    const first = group[0]!;
    issues.push({ groupKey: first.groupKey, name: first.groupKey.split("|").pop()!, ...ISSUE_OF[end] });
  }
  return issues;
}

function canUndoRun(run: OrganizeRun, entries: JournalEntry[], active: boolean): boolean {
  if (active) return false;
  if (run.status === "undoing") return true;
  if (run.status === "done" || run.status === "stopped" || run.status === "failed") {
    return entries.some((entry) => MOVED.has(entry.outcome));
  }
  return false;
}

interface OrganizeState {
  plans: Map<string, { rows: OrganizeRow[]; destinationId: string; allTogether: boolean }>;
  run: OrganizeRun | null;
  entries: JournalEntry[];
  timers: ReturnType<typeof setTimeout>[];
  seq: number;
  runCounter: number;
  planCounter: number;
  active: boolean;
  stopped: boolean;
  waiting: boolean;
  rateLimitedAt: number | null;
  retried: boolean;
}

/** The offline organizer: same command shapes and event order as the core,
 *  with a switch for every state of the approved pictures. */
export function syntheticOrganize(accountFor: (sessionId: string) => string, options: SyntheticOrganizeOptions = {}): LibraryOrganizePort {
  const states = new Map<string, OrganizeState>();
  const handlers = new Set<(event: OrganizeProgress) => void>();
  const stepDelay = options.organizeStepDelayMs && options.organizeStepDelayMs > 0 ? options.organizeStepDelayMs : 500;
  const mode = options.organizeMode;

  function stateOf(sessionId: string): OrganizeState {
    const account = accountFor(sessionId);
    let value = states.get(account);
    if (!value) {
      value = { plans: new Map(), run: null, entries: [], timers: [], seq: 0, runCounter: 0, planCounter: 0, active: false, stopped: false, waiting: false, rateLimitedAt: null, retried: false };
      states.set(account, value);
    }
    return value;
  }

  function undoResult(entries: JournalEntry[]): OrganizeUndoResult {
    const result: OrganizeUndoResult = { restored: 0, trashedFolders: 0, left: [], leftTotal: 0 };
    for (const entry of entries) {
      if (entry.outcome === "undone") {
        if (entry.isFolderCreate) result.trashedFolders += 1;
        else result.restored += 1;
      }
      if (entry.undoLeftReason) {
        result.leftTotal += 1;
        if (result.left.length < STATUS_LIST_LIMIT) result.left.push({ entryId: entry.entryId, name: entry.name, reason: entry.undoLeftReason });
      }
    }
    return result;
  }

  function emit(state: OrganizeState, sessionId: string) {
    const run = state.run;
    if (!run) return;
    const undo = run.status === "undoing" || run.status === "undone";
    const event: OrganizeProgress = {
      sessionId,
      runId: run.runId,
      seq: ++state.seq,
      status: run.status,
      ...countsOf(state.entries, undo),
      errorCode: run.errorCode,
    };
    for (const handler of handlers) handler(event);
  }

  function clearTimers(state: OrganizeState) {
    for (const timer of state.timers.splice(0)) clearTimeout(timer);
  }

  function later(state: OrganizeState, fn: () => void, ms: number) {
    state.timers.push(setTimeout(fn, ms));
  }

  function finish(state: OrganizeState, sessionId: string, status: OrganizeRun["status"], errorCode: string | null) {
    if (!state.run) return;
    state.run = { ...state.run, status, errorCode, resumeAt: null, updatedAt: Date.now(), finishedAt: status === "done" || status === "undone" ? Date.now() : null };
    state.active = false;
    state.waiting = false;
    emit(state, sessionId);
  }

  function planEntries(rows: OrganizeRow[], selectedRowIds: string[] | null, destinationId: string): JournalEntry[] {
    const selected = rows.filter((row) => selectedRowIds ? selectedRowIds.includes(row.rowId) : row.ticked);
    const entries: JournalEntry[] = [];
    for (const row of selected) {
      const madeFolder = row.decision === "own_folder" ? `made-${row.rowId}` : null;
      if (madeFolder) {
        entries.push({ groupKey: row.rowId, entryId: madeFolder, name: row.targetFolderName ?? row.key.number, parentBefore: destinationId, intendedParent: destinationId, outcome: "planned", madeFolder: null, isFolderCreate: true, undoLeftReason: null });
      }
      for (const entry of row.entries) {
        entries.push({
          groupKey: row.rowId, entryId: entry.entryId, name: entry.name, parentBefore: entry.parentId,
          intendedParent: row.decision === "pair" ? (entry.kind === "unit" ? destinationId : row.unitId ?? destinationId) : madeFolder ?? destinationId,
          outcome: "planned", madeFolder: null, isFolderCreate: false, undoLeftReason: null,
        });
      }
    }
    return entries;
  }

  function groupKeys(entries: JournalEntry[]): string[] {
    return [...new Set(entries.map((entry) => entry.groupKey))];
  }

  function runForward(state: OrganizeState, sessionId: string, fromGroup: number) {
    const keys = groupKeys(state.entries);
    const failedGroups = mode === "failed" && !state.retried ? new Set(keys.slice(-2)) : new Set<string>();
    let index = fromGroup;
    const step = () => {
      if (state.stopped || !state.run) return;
      if (index >= keys.length) {
        // As the core: a run that left failures behind ends stopped, so it can be taken up again.
        const failures = state.entries.some((entry) => entry.outcome === "failed" || entry.outcome === "unknown");
        finish(state, sessionId, failures ? "stopped" : "done", failures ? "failed" : null);
        return;
      }
      const key = keys[index]!;
      if (mode === "rate-limited" && index === 2 && state.rateLimitedAt !== 2) {
        state.waiting = true;
        state.rateLimitedAt = 2;
        state.run = { ...state.run, errorCode: "rate_limited", resumeAt: Date.now() + RATE_LIMIT_WAIT_MS };
        emit(state, sessionId);
        later(state, () => {
          if (state.stopped || !state.run) return;
          state.waiting = false;
          state.run = { ...state.run, errorCode: null, resumeAt: null };
          step();
        }, RATE_LIMIT_WAIT_MS);
        return;
      }
      const failed = failedGroups.has(key);
      state.entries = state.entries.map((entry) => entry.groupKey === key && entry.outcome === "planned"
        ? { ...entry, outcome: failed ? "failed" : "moved", madeFolder: entry.isFolderCreate && !failed ? entry.entryId : entry.madeFolder }
        : entry);
      index += 1;
      emit(state, sessionId);
      later(state, step, stepDelay);
    };
    step();
  }

  function runUndo(state: OrganizeState, sessionId: string) {
    const keys = groupKeys(state.entries).reverse();
    let index = 0;
    let leftUsed = false;
    const step = () => {
      if (state.stopped || !state.run) return;
      if (index >= keys.length) {
        finish(state, sessionId, "undone", null);
        return;
      }
      const key = keys[index]!;
      state.entries = state.entries.map((entry) => {
        if (entry.groupKey !== key) return entry;
        if (entry.outcome !== "moved" && entry.outcome !== "pending" && entry.outcome !== "unknown") return entry;
        if (mode === "undo-left" && !leftUsed && !entry.isFolderCreate) {
          leftUsed = true;
          return { ...entry, undoLeftReason: "moved_again" };
        }
        return { ...entry, outcome: "undone" };
      });
      index += 1;
      emit(state, sessionId);
      later(state, step, stepDelay);
    };
    step();
  }

  function startRun(state: OrganizeState, sessionId: string, direction: "forward" | "undo") {
    state.active = true;
    state.stopped = false;
    state.waiting = false;
    state.rateLimitedAt = null;
    state.run = {
      ...state.run!,
      status: direction === "forward" ? "running" : "undoing",
      errorCode: null,
      resumeAt: null,
      updatedAt: Date.now(),
    };
    emit(state, sessionId);
    if (direction === "forward") {
      const keys = groupKeys(state.entries);
      const firstPlanned = keys.findIndex((key) => state.entries.some((entry) => entry.groupKey === key && entry.outcome === "planned"));
      runForward(state, sessionId, firstPlanned < 0 ? keys.length : firstPlanned);
    } else {
      runUndo(state, sessionId);
    }
  }

  return {
    async organizePlan({ expectedSessionId, folderIds, destinationId, allTogether }) {
      const state = stateOf(expectedSessionId);
      const rows = seedRows(options.organizeGroups ?? DEFAULT_GROUPS, destinationId, allTogether);
      const planId = `organize-plan-${++state.planCounter}`;
      state.plans.set(planId, { rows, destinationId, allTogether });
      const page = rows.slice(0, ORGANIZE_PLAN_PAGE_LIMIT);
      const ready = rows.filter((row) => row.decision !== "left_out").length;
      return {
        planId, destinationId, allTogether,
        total: rows.length, ready, leftOut: rows.length - ready,
        rows: page, nextCursor: rows.length > ORGANIZE_PLAN_PAGE_LIMIT ? String(ORGANIZE_PLAN_PAGE_LIMIT) : null,
        notices: mode === "notice" ? [{ folderId: folderIds[0] ?? "lib-root-a", name: "影库示例 A", reason: "incomplete_index" }] : [],
        metadataKept: mode === "notice" ? [{ folderId: "lib-work-01", name: "ABP-100 示例作品 01" }] : [],
      };
    },
    async organizePlanPage({ expectedSessionId, planId, cursor, limit }) {
      const state = stateOf(expectedSessionId);
      const plan = state.plans.get(planId);
      if (!plan || limit < 1 || limit > ORGANIZE_PLAN_PAGE_LIMIT) throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
      const start = cursor ? Number(cursor) : 0;
      const page = plan.rows.slice(start, start + limit);
      return { rows: page, nextCursor: start + limit < plan.rows.length ? String(start + limit) : null };
    },
    async organizeStart({ expectedSessionId, planId, selectedRowIds }) {
      if (mode === "start-fail") throw { code: "ipc_failed", messageKey: "ipc.failed", retry: "manual" };
      const state = stateOf(expectedSessionId);
      const plan = state.plans.get(planId);
      if (!plan) throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
      const existing = state.run?.planId === planId ? state.run : null;
      if (existing) return { runId: existing.runId };
      if (state.run?.status === "undoing") {
        throw { code: "undo_unfinished", messageKey: "ipc.request_conflict", retry: "none" };
      }
      if (state.active) {
        throw { code: "request_conflict", messageKey: "ipc.request_conflict", retry: "none" };
      }
      const runId = `organize-run-${++state.runCounter}`;
      state.entries = planEntries(plan.rows, selectedRowIds ?? null, plan.destinationId);
      const now = Date.now();
      state.run = { runId, planId, status: "running", destinationId: plan.destinationId, allTogether: plan.allTogether, createdAt: now, startedAt: now, updatedAt: now, finishedAt: null, errorCode: null, resumeAt: null };
      startRun(state, expectedSessionId, "forward");
      return { runId };
    },
    async organizeStatus({ expectedSessionId }): Promise<OrganizeStatus> {
      const state = stateOf(expectedSessionId);
      const { run, entries } = state;
      const undo = run?.status === "undoing" || run?.status === "undone";
      const issues = issuesOf(entries);
      const moving = entries.find((entry) => entry.outcome === "pending") ?? entries.find((entry) => entry.outcome === "planned");
      return {
        seq: state.seq,
        run,
        counts: countsOf(entries, undo),
        currentName: state.active && run?.status === "running" && moving ? moving.name : null,
        canUndo: run !== null && canUndoRun(run, entries, state.active),
        issues: issues.slice(0, STATUS_LIST_LIMIT),
        issuesTotal: issues.length,
        undo: undoResult(entries),
      };
    },
    async organizeStop({ expectedSessionId }) {
      const state = stateOf(expectedSessionId);
      if (!state.run || !["planned", "running", "undoing"].includes(state.run.status)) return;
      state.active = false;
      state.stopped = true;
      clearTimers(state);
      const undo = state.run.status === "undoing";
      state.run = { ...state.run, status: undo ? "undoing" : "stopped", errorCode: "stopped", resumeAt: null, updatedAt: Date.now() };
      state.waiting = false;
      emit(state, expectedSessionId);
    },
    async organizeResume({ expectedSessionId }) {
      const state = stateOf(expectedSessionId);
      if (!state.run || !["planned", "running", "stopped", "failed"].includes(state.run.status)) {
        throw { code: "operation_not_found", messageKey: "ipc.not_found", retry: "none" };
      }
      if (state.active) {
        throw { code: "request_conflict", messageKey: "ipc.request_conflict", retry: "none" };
      }
      state.retried = true;
      state.entries = state.entries.map((entry) => entry.outcome === "failed" || entry.outcome === "unknown" ? { ...entry, outcome: "planned" } : entry);
      startRun(state, expectedSessionId, "forward");
      return { runId: state.run.runId };
    },
    async organizeUndo({ expectedSessionId }) {
      const state = stateOf(expectedSessionId);
      if (!state.run) throw { code: "operation_not_found", messageKey: "ipc.not_found", retry: "none" };
      if (state.run.status === "undone") return { runId: state.run.runId };
      if (state.active) {
        throw { code: "request_conflict", messageKey: "ipc.request_conflict", retry: "none" };
      }
      startRun(state, expectedSessionId, "undo");
      return { runId: state.run.runId };
    },
    async onOrganizeProgress(handler) {
      // Each subscription ends alone, as with the host: StrictMode subscribes the same function twice.
      const own = (event: OrganizeProgress) => handler(event);
      handlers.add(own);
      return () => handlers.delete(own);
    },
  };
}
