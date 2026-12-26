import type { ScrapeSection, ScrapeRowState } from "../../domain/queues";
import { failedRows, libraryWorkLabel, workUnread, type ScrapeJobState } from "../../features/library";
import { zhCN } from "../../locales/zh-CN";

const SHOWN_ROWS = 50;

/** SCT-6 a: a running look-up is one task and a running batch of writes one; waiting results are none. */
export function scrapeActiveCount({ lookup, writeProgress }: ScrapeJobState): number {
  return Number(lookup.visible && lookup.running) + Number(writeProgress.running);
}

/** What is looked up now, then the newest results; works that still wait only fill the list up. */
function newestRows(rows: ScrapeJobState["rows"]): ScrapeJobState["rows"] {
  const running: typeof rows = [];
  const settled: typeof rows = [];
  for (let index = rows.length - 1; index >= 0; index -= 1) {
    const row = rows[index]!;
    if (row.outcome) settled.push(row);
    else if (row.stage) running.push(row);
  }
  const newest = [...running, ...settled].slice(0, SHOWN_ROWS);
  return newest.length === SHOWN_ROWS ? newest
    : [...newest, ...rows.filter((row) => !row.outcome && !row.stage).slice(0, SHOWN_ROWS - newest.length)];
}

function rowState(row: ScrapeJobState["rows"][number]): ScrapeRowState {
  if (row.refused !== undefined) return "failed";
  return row.outcome?.kind ?? (row.stage ? "running" : "queued");
}

// reuse-ignore: converts the library job state into the independent queue-domain view.
export function scrapeBallSection(state: ScrapeJobState): ScrapeSection | undefined {
  const { lookup, writeProgress } = state;
  if (!lookup.visible && !writeProgress.running) return undefined;
  const writing = writeProgress.running;
  const phase = writing ? "writing" : state.loadingList ? "reading" : lookup.running ? "looking" : "waiting";
  const recent = writing
    ? state.progressRows.map((row) => ({ folderId: row.folderId, name: row.title,
      state: ({ queued: "write_waiting", writing: "writing", done: "written", failed: "failed" } as const)[row.state] }))
    : newestRows(state.rows).map((row) => ({ folderId: row.work.folderId, state: rowState(row),
      name: workUnread(state.names, row.work.folderId, row.work) ? zhCN.library.scrape.reading : libraryWorkLabel(row.work) }));
  return {
    phase, done: writing ? writeProgress.done : lookup.done, total: writing ? writeProgress.total : lookup.total,
    matched: lookup.matched, unmatched: failedRows(state.rows, state.unfinished).length,
    activeCount: scrapeActiveCount(state),
    action: writing ? "stop_writing" : lookup.running ? "stop" : "discard",
    recent, progressHidden: writing ? state.progressHidden : Math.max(0, state.rows.length - recent.length),
  };
}
