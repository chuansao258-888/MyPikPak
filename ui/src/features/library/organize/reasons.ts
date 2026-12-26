import { zhCN } from "../../../locales/zh-CN";
import type { OrganizeProgress, OrganizeRow, OrganizeRun, OrganizeStatus } from "../../../domain/library";
import { portErrorCode } from "../../../domain/portError";

const text = zhCN.library.organize;

/** A rate limit may carry its wait (`rate_limited:<ms>`); it reads and behaves
 *  like `rate_limited`. */
export function organizeCode(code: string): string {
  return code.startsWith("rate_limited:") ? "rate_limited" : code;
}

/** LIB-B47: every code of the generated type has a text of its own in the
 *  locale file; an unknown code shows the general text, never the code. */
export function organizeReasonText(code: string | null | undefined): string {
  if (!code) return text.fallbackReason;
  const key = organizeCode(code);
  return (text.reasons as Record<string, string>)[key]
    ?? (text.errorCodes as Record<string, string>)[key]
    ?? text.fallbackReason;
}

export function organizeErrorText(code: string | null | undefined): string {
  if (!code) return text.fallbackReason;
  const key = organizeCode(code);
  return (text.errorCodes as Record<string, string>)[key]
    ?? (text.reasons as Record<string, string>)[key]
    ?? text.fallbackReason;
}

const REFUSAL_CODES = new Set([
  "undo_unfinished",
  "request_conflict",
  "destination_missing",
  "drive_not_found",
  "stale_session",
  "session_changed",
  "operation_not_found",
  "ipc_failed",
]);

/** A refused start, continue or undo names its reason when it has one. */
export function organizeRefusalText(error: unknown, general: string): string {
  const code = portErrorCode(error);
  return code !== null && REFUSAL_CODES.has(code) ? organizeErrorText(code) : general;
}

export function organizeUndoLeftText(code: string | null | undefined): string {
  if (!code) return text.fallbackReason;
  return (text.undoLeftReasons as Record<string, string>)[code] ?? text.fallbackReason;
}

export type OrganizeRunView =
  | "idle" | "running" | "waiting" | "stopped" | "done" | "failed"
  | "undoing" | "undoWaiting" | "undoStopped" | "undone";

/** Run status codes of the organizer (domain), classified with the same set
 *  idiom as domain/portError.ts; these are not port failures. */
const RATE_LIMITED_CODES = new Set(["rate_limited"]);

/** LIB-B45/B46: the status plus the error code name one state of the run.
 *  A stopped undo stays an undo (`undoing` + code); a rate-limited run is
 *  still running and goes on by itself at `resumeAt`. */
// reuse-ignore: classifies the organizer run status strings into a view; OrganizeRunStatus is the wire type it reads
export function organizeRunView(run: Pick<OrganizeRun, "status" | "errorCode"> | null): OrganizeRunView {
  if (!run) return "idle";
  const code = run.errorCode ? organizeCode(run.errorCode) : null;
  switch (run.status) {
    case "planned": return "stopped";
    case "running": return RATE_LIMITED_CODES.has(code ?? "") ? "waiting" : "running";
    case "undoing": return code ? (RATE_LIMITED_CODES.has(code) ? "undoWaiting" : "undoStopped") : "undoing";
    case "stopped": return "stopped";
    case "failed": return "failed";
    case "done": return "done";
    case "undone": return "undone";
  }
}

export function organizeRunActive(view: OrganizeRunView): boolean {
  return view === "running" || view === "waiting" || view === "undoing" || view === "undoWaiting";
}

export function organizeIsUndo(view: OrganizeRunView): boolean {
  return view === "undoing" || view === "undoWaiting" || view === "undoStopped" || view === "undone";
}

/** LIB-B39/B46: a run asks to go on when it stopped before the end; an undo
 *  that stopped continues as an undo, never as 继续整理. */
export function organizeCanResume(run: OrganizeRun | null): boolean {
  return run !== null && (run.status === "planned" || run.status === "stopped" || run.status === "failed");
}

export function organizeCanContinueUndo(run: OrganizeRun | null): boolean {
  return organizeRunView(run) === "undoStopped";
}

/** LIB-B56: the run went through every group and some failed. The service ends
 *  it as stopped with this code, so 重试 can take up the failed ones again. */
export function organizeEndedIncomplete(run: Pick<OrganizeRun, "status" | "errorCode"> | null): boolean {
  return run !== null && (run.status === "stopped" || run.status === "failed") && run.errorCode === "failed";
}

/** LIB-B40/B46: undo is offered for the last run in any state that moved
 *  something (a stopped one too), never beside another run. */
export function organizeCanUndo(run: OrganizeRun | null, canUndo: boolean | null, moved: number): boolean {
  if (!run || run.status === "undone") return false;
  const view = organizeRunView(run);
  if (organizeRunActive(view) || view === "undoStopped") return false;
  // null: the service has not answered since the run changed; the event's count stands in.
  return canUndo ?? moved > 0;
}

export function formatOrganizeClock(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

/** The counts a progress event carries, taken from the status after a restart
 *  so the popover stands without waiting for the next event. */
export function organizeProgressFromStatus(status: OrganizeStatus, sessionId: string): OrganizeProgress | null {
  const run = status.run;
  if (!run) return null;
  return {
    sessionId,
    runId: run.runId,
    seq: status.seq,
    status: run.status,
    ...status.counts,
    errorCode: run.errorCode ?? null,
  };
}

export function organizeRowTitle(row: OrganizeRow): string {
  const unit = row.entries.find((entry) => entry.kind === "unit");
  const video = row.entries.find((entry) => entry.kind === "video");
  const name = row.targetFolderName ?? unit?.name ?? (video ? video.name.replace(/\.[A-Za-z0-9]{2,4}$/, "") : row.key.number);
  // Most folders begin with their number: it stands once in the title.
  const { number } = row.key;
  const rest = name.slice(number.length);
  const leads = name.toLowerCase().startsWith(number.toLowerCase()) && !/^[A-Za-z0-9]/.test(rest);
  const title = leads ? rest.replace(/^[\s._-]+/, "") : name;
  return title ? `${number} · ${title}` : number;
}

const PART_MARK = /(?:^|[^A-Za-z0-9])(cd\s*\d+|part\s*\d+|disc\s*\d+)/i;

function videosLabel(row: OrganizeRow): string {
  const videos = row.entries.filter((entry) => entry.kind === "video");
  if (videos.length <= 1) return text.rowVideo;
  const parts = videos.map((video) => video.name.match(PART_MARK)?.[1]?.replace(/\s+/g, "") ?? null);
  if (parts.every((part): part is string => part !== null)) {
    return text.rowVideosParts(videos.length, parts.join("、"));
  }
  return text.rowVideos(videos.length);
}

function joinPath(path: string, name: string | null | undefined): string {
  return name ? `${path} / ${name}` : path;
}

/** The second line of a row: what moves where, or why the group is left out. */
export function organizeRowSummary(row: OrganizeRow, destinationPath: string): string {
  if (row.mismatch) {
    const names = text.mismatchNames(row.mismatch.unitName, row.mismatch.looseName);
    return row.mismatch.better ? `${names}，${text.betterHint(row.mismatch.better.number)}` : names;
  }
  const units = row.entries.filter((entry) => entry.kind === "unit").length;
  const target = joinPath(destinationPath, row.targetFolderName);
  switch (row.decision) {
    case "pair":
      return `${videosLabel(row)} + ${text.rowUnits(units)} ${text.rowArrow} ${target}`;
    case "own_folder":
      return `${videosLabel(row)} ${text.rowArrow} ${text.rowNewFolder} ${target}`;
    case "move_only":
      return `${text.rowUnits(units)} ${text.rowArrow} ${target}`;
    case "left_out":
      return organizeReasonText(row.reason);
  }
}

export interface OrganizeRowGroups {
  ready: OrganizeRow[];
  mismatch: OrganizeRow[];
  leftOut: OrganizeRow[];
}

/** LIB-B42: pairs whose names do not fit stand in a group of their own,
 *  unticked, with both names; the rest of the left out groups share the list. */
export function splitOrganizeRows(rows: readonly OrganizeRow[]): OrganizeRowGroups {
  const ready: OrganizeRow[] = [];
  const mismatch: OrganizeRow[] = [];
  const leftOut: OrganizeRow[] = [];
  for (const row of rows) {
    if (row.decision !== "left_out") ready.push(row);
    else if (row.reason === "same_number_different_name") mismatch.push(row);
    else leftOut.push(row);
  }
  return { ready, mismatch, leftOut };
}
