import type { LibraryWriteOp } from "../../../domain/library";
import { failedWrite, type Ledger } from "./ledger";
import { needsCheck, type PreviewRow } from "./rows";

export interface ScrapeRunOptions {
  overwriteCover: boolean;
  withSubtitles: boolean;
  auto: boolean;
}

export interface BatchRun {
  id: number;
  jobId: string | null;
  folderIds: Set<string>;
  options: ScrapeRunOptions;
  /** Switches off on 停止 / 停止写入 / 放弃结果 without removing the run. */
  auto: boolean;
  /** True once the completion notice has been emitted or the run was discarded. */
  ended: boolean;
  /** Works refused once by the core; never sent automatically again. */
  refused: Set<string>;
  /** Works returned to 可写入 after a failed/unknown write; never sent automatically again. */
  givenBack: Set<string>;
}

export interface AutoCommitGroup {
  runId: number;
  jobId: string;
  folderIds: string[];
  overwriteCover: boolean;
  withSubtitles: boolean;
  /** True while the run has not emitted its end notice yet. */
  suppressWriteNotice: boolean;
}

export interface RunNoticeCounts {
  auto: boolean;
  written: number;
  ready: number;
  toChoose: number;
  notFound: number;
  /** Failed lookup or waiting for a site check. */
  failedOrCheck: number;
  writeFailed: number;
}

export interface RunNotice {
  runId: number;
  counts: RunNoticeCounts;
  chip?: "choose";
}

export interface RunSnapshot {
  rowsById: ReadonlyMap<string, PreviewRow>;
  writes: Ledger;
  opByFolder: ReadonlyMap<string, LibraryWriteOp>;
  eligible: (row: PreviewRow) => boolean;
}

/**
 * Pure registry of batch look-up runs started in this session (LC-146 R2-R4).
 * Results hydrated after a restart never enter a run and are never auto-written.
 */
export class BatchRunRegistry {
  private nextId = 1;
  private runs = new Map<number, BatchRun>();
  private owner = new Map<string, number>();

  create(folderIds: readonly string[], options: ScrapeRunOptions): BatchRun | null {
    const unique = [...new Set(folderIds)];
    if (!unique.length) return null;
    const id = this.nextId++;
    const run: BatchRun = {
      id,
      jobId: null,
      folderIds: new Set(unique),
      options: { ...options },
      auto: options.auto,
      ended: false,
      refused: new Set(),
      givenBack: new Set(),
    };
    for (const folderId of unique) {
      const previousId = this.owner.get(folderId);
      if (previousId !== undefined) this.runs.get(previousId)?.folderIds.delete(folderId);
      this.owner.set(folderId, id);
    }
    this.runs.set(id, run);
    return run;
  }

  attachJob(runId: number, jobId: string) {
    const run = this.runs.get(runId);
    if (run && !run.ended) run.jobId = jobId;
  }

  /** Removes a run whose look-up failed or was cancelled before starting. */
  discard(runId: number) {
    const run = this.runs.get(runId);
    if (!run) return;
    run.ended = true;
    run.auto = false;
    for (const folderId of run.folderIds) {
      if (this.owner.get(folderId) === runId) this.owner.delete(folderId);
    }
    this.runs.delete(runId);
  }

  /** Ends every run of a job that was stopped or replaced so none emits a notice. */
  clearJob(jobId: string | null) {
    for (const [id, run] of this.runs) {
      if (jobId === null || run.jobId === jobId || run.jobId === null) {
        this.discard(id);
      }
    }
  }

  disableAuto() {
    for (const run of this.runs.values()) {
      run.auto = false;
    }
  }

  markRefused(folderIds: Iterable<string>) {
    for (const folderId of folderIds) {
      const runId = this.owner.get(folderId);
      if (runId !== undefined) this.runs.get(runId)?.refused.add(folderId);
    }
  }

  markGivenBack(folderIds: Iterable<string>) {
    for (const folderId of folderIds) {
      const runId = this.owner.get(folderId);
      if (runId !== undefined) this.runs.get(runId)?.givenBack.add(folderId);
    }
  }

  getRun(runId: number): BatchRun | undefined {
    return this.runs.get(runId);
  }

  ownerOf(folderId: string): BatchRun | undefined {
    const runId = this.owner.get(folderId);
    return runId !== undefined ? this.runs.get(runId) : undefined;
  }

  hasRuns(): boolean {
    return this.runs.size > 0;
  }

  /** Groups currently eligible works belonging to `auto` runs, each with its own options. */
  collectAutoCommits(rows: readonly PreviewRow[], snapshot: RunSnapshot): AutoCommitGroup[] {
    const grouped = new Map<number, AutoCommitGroup>();
    for (const row of rows) {
      const folderId = row.work.folderId;
      if (!snapshot.eligible(row)) continue;
      if (snapshot.opByFolder.has(folderId)) continue;
      const writeState = snapshot.writes.get(folderId)?.state;
      if (writeState === "waiting" || writeState === "writing" || writeState === "written") continue;
      const run = this.ownerOf(folderId);
      if (!run || !run.auto || !run.jobId) continue;
      if (run.refused.has(folderId) || run.givenBack.has(folderId)) continue;
      let group = grouped.get(run.id);
      if (!group) {
        group = {
          runId: run.id,
          jobId: run.jobId,
          folderIds: [],
          overwriteCover: run.options.overwriteCover,
          withSubtitles: run.options.withSubtitles,
          suppressWriteNotice: !run.ended,
        };
        grouped.set(run.id, group);
      }
      group.folderIds.push(folderId);
    }
    return [...grouped.values()];
  }

  /** Returns notices for runs whose works have all left lookup/choice/write states. */
  collectNotices(snapshot: RunSnapshot): RunNotice[] {
    const notices: RunNotice[] = [];
    for (const run of this.runs.values()) {
      if (run.ended || !run.jobId || !run.folderIds.size) continue;
      const counts = this.countRun(run, snapshot);
      if (!counts) continue;
      run.ended = true;
      notices.push({
        runId: run.id,
        counts,
        chip: counts.toChoose > 0 ? "choose" : undefined,
      });
    }
    return notices;
  }

  private countRun(run: BatchRun, snapshot: RunSnapshot): RunNoticeCounts | null {
    const counts: RunNoticeCounts = {
      auto: run.options.auto,
      written: 0,
      ready: 0,
      toChoose: 0,
      notFound: 0,
      failedOrCheck: 0,
      writeFailed: 0,
    };
    for (const folderId of run.folderIds) {
      const write = snapshot.writes.get(folderId);
      const op = snapshot.opByFolder.get(folderId);
      const row = snapshot.rowsById.get(folderId);
      if (write?.state === "waiting" || write?.state === "writing") return null;
      if (write?.state === "written") {
        counts.written += 1;
        continue;
      }
      if (op) {
        if (failedWrite(op)) {
          counts.writeFailed += 1;
          continue;
        }
        return null;
      }
      if (!row || !row.outcome || row.choosing) return null;
      if (row.skipped) continue;
      if (row.outcome.kind === "ambiguous") {
        counts.toChoose += 1;
      } else if (row.outcome.kind === "matched") {
        if (row.refused !== undefined || run.refused.has(folderId)) {
          counts.failedOrCheck += 1;
        } else if (snapshot.eligible(row)) {
          // Wait for the auto-commit pass to take this work when auto is still on.
          if (run.auto && !run.givenBack.has(folderId)) return null;
          counts.ready += 1;
        } else {
          return null;
        }
      } else if (needsCheck(row) || row.outcome.kind === "failed") {
        counts.failedOrCheck += 1;
      } else if (row.outcome.kind === "not_found") {
        counts.notFound += 1;
      }
    }
    return counts;
  }
}
