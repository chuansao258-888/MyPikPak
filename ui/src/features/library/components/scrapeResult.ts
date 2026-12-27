import type { LibraryWriteOp, ScrapeCandidate } from "../../../domain/library";
import { formatTimeOfDay } from "../../../domain/format";
import { DRIVE_SPACE_MESSAGE_KEYS } from "../../../domain/driveSpace";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { PreviewRow } from "../scrapeJob";
import type { SiteCheckState } from "../scrapeJob/siteCheck";
import { needsCheck, rowFailed } from "../scrapeJob/rows";

export { needsCheck, rowFailed } from "../scrapeJob/rows";

const text = zhCN.library.scrape;
// UI-22: Unknown write error codes use the general write message.
const WRITE_ERROR_KEYS: Record<string, string> = {
  ...DRIVE_SPACE_MESSAGE_KEYS,
  drive_not_found: "drive.not_found",
  drive_load_failed: "drive.load_failed",
  rate_limited: "ipc.rate_limited",
  storage_failed: "transfer.storage_failed",
};

// LIB-R1-3: The failing write step determines the reason for invalid input.
export function reason(code: string | null, step?: LibraryWriteOp["step"]) {
  if (!code) return text.interrupted;
  switch (code) {
    case "invalid_input": return step === "upload" ? text.upload_rejected : text.invalid_input;
    case "network_failed": return text.network_failed;
    case "scrape_login_required":
    case "library.scrape.login_required": return text.login_required;
    case "scrape_source_unavailable":
    case "library.scrape.source_unavailable": return text.source_unavailable;
    case "cancelled": return text.cancelled;
    case "request_conflict":
      return step === "organize" ? zhCN.files.nameTakenFolder
        : step === "rename" ? zhCN.files.nameTakenFile
          : resolveMessage("library.write.failed");
    default: return resolveMessage(WRITE_ERROR_KEYS[code] ?? (code.includes(".") ? code : "library.write.failed"));
  }
}

// COV-2: Missing and unreachable covers both mean no picture was obtained.
export function withoutCover(cover: ScrapeCandidate["cover"] | undefined) {
  return cover === "no_official_cover" || cover === "cover_unreachable";
}

// reuse-ignore: formats candidate fields for the result row rather than defining candidate data.
export function additions(hit: ScrapeCandidate, overwriteCover: boolean) {
  // LC-80: A work without `cover` in the fields has one. Overwriting replaces it, except with a marked JavDB cover.
  const replacesCover = overwriteCover && !hit.fields.includes("cover") && !withoutCover(hit.cover) && hit.cover !== "jav_db_marked";
  return [
    hit.tags && text.tags(hit.tags),
    hit.actors && text.actors(hit.actors),
    hit.removedActors?.length && text.removedActors(hit.removedActors),
    hit.directors && text.directors(hit.directors),
    ...hit.fields.map((field) => text.fields[field as keyof typeof text.fields]).filter(Boolean).map((name) => `+${name}`),
    replacesCover && text.replacesCover,
  ].filter(Boolean).join("，");
}

/** 未匹配, on the page and in the ball: a work with an unfinished write stands there as that write. */
export function failedRows(rows: readonly PreviewRow[], unfinished: readonly LibraryWriteOp[]) {
  const open = new Set(unfinished.map((op) => op.folderId));
  return rows.filter((row) => !open.has(row.work.folderId) && rowFailed(row));
}

// reuse-ignore: derives row presentation from a candidate and its lookup state.
export function scrapeResult(row: PreviewRow, overwrite: boolean, siteCheck: SiteCheckState = "idle") {
  const { outcome, step, detail } = row;
  const hit = outcome?.kind === "matched" ? outcome.value : null;
  const timedOut = outcome?.kind === "failed" && outcome.value === "timeout";
  const check = needsCheck(row);
  const settled = Boolean(outcome);
  const pendingDetail = !settled && !detail && !row.stage;
  const refused = !step && row.refused !== undefined;
  const status = step ? text.steps[step]
    : refused ? text.writeRefused
    : check ? `${siteCheck === "open" ? text.siteCheck.waiting : text.siteCheck.status} · ${text.sources.jav_library}`
    : !outcome ? (pendingDetail ? text.waiting : text.searching)
    : timedOut ? text.timeout
    : hit?.cover === "no_official_cover" ? text.noCover
    : hit?.cover === "cover_unreachable" ? text.coverUnreachable : text[outcome.kind];
  // L18: A missing cover is a warning, rather than a successful match.
  const noCover = !step && !refused && withoutCover(hit?.cover);
  const statusKey = check ? "needs-check" : refused ? "failed" : noCover ? "no-cover" : step ?? outcome?.kind ?? (pendingDetail ? "waiting" : "searching");
  // R5-9: Show the JavDB source only when its picture will be written.
  const writesCover = Boolean(hit && (hit.fields.includes("cover") || (overwrite && hit.cover === "jav_db_clean")));
  // LC-45: A JavDB cover identifies its source before writing.
  const javDbCover = !writesCover || step || refused ? "" : hit?.cover === "jav_db_clean" ? text.javDbCover
    : hit?.cover === "jav_db_marked" ? text.javDbMarked : "";
  const stageLine = !settled && !step
    ? row.stage === "cover" ? (detail ? text.stage.coverMatching : text.stage.cover)
      : row.stage === "metadata" || !detail ? text.stage.metadata : text.stage.coverMatching
    : "";
  const why = stageLine || (refused ? row.refused ? reason(row.refused) : resolveMessage("library.write.failed") : "") || (outcome?.kind === "failed" && !timedOut && !step && !check
    ? row.refusedBy ? text.refused(text.sources[row.refusedBy], row.retryAt == null ? null : formatTimeOfDay(row.retryAt)) : reason(outcome.value) : "")
    || (noCover ? hit?.cover === "cover_unreachable" ? text.coverUnreachableWhy : text.noCoverWhy : "");
  return { hit, status, statusKey, noCover, javDbCover, why, matchingCover: !settled && (row.stage === "cover" || Boolean(detail)) };
}
