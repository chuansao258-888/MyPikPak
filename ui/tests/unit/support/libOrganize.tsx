import { act, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { vi } from "vitest";
import { useOrganize, type OrganizeModel } from "../../../src/features/library/organize/useOrganize";
import { OrganizeFlow } from "../../../src/features/library/organize/OrganizeFlow";
import { OrganizeResultNotice } from "../../../src/features/library/organize/OrganizeResultNotice";
import { OrganizeRunPanel } from "../../../src/features/library/organize/OrganizeRunPanel";
import { LibraryMenus } from "../../../src/features/library/components/LibraryMenus";
import { ScrapeProgress } from "../../../src/features/library/components/ScrapeProgress";
import { useScrapeJob } from "../../../src/features/library/hooks/useScrapeJob";
import type {
  LibraryPort,
  OrganizePlan,
  OrganizeProgress,
  OrganizeRow,
  OrganizeRun,
  OrganizeStatus,
} from "../../../src/domain/library";
import type { DriveEntry } from "../../../src/domain/drive";
import { zhCN } from "../../../src/locales/zh-CN";

export const SESSION = "session-organize";
export const ACCOUNT = "account-organize";
export const text = zhCN.library.organize;

export const videoEntry = (id: string, name: string) => ({ entryId: id, parentId: "root-a", name, kind: "video" as const, sizeBytes: 900_000_000 });
export const unitEntry = (id: string, name: string) => ({ entryId: id, parentId: "root-b", name, kind: "unit" as const, sizeBytes: null });

export function fixtureRows(): OrganizeRow[] {
  return [
    { rowId: "demo|DEMO-001", key: { family: "demo", number: "DEMO-001" }, decision: "pair", ticked: true, unitId: "u1", targetFolderName: "DEMO-001.示例作品.女優", entries: [videoEntry("v1", "(示例)(DEMO-001)示例作品.wmv"), unitEntry("u1", "DEMO-001.示例作品.女優")] },
    { rowId: "demo|DEMO-002", key: { family: "demo", number: "DEMO-002" }, decision: "own_folder", ticked: true, targetFolderName: "DEMO-002 示例作品", entries: [videoEntry("v2", "(示例)(DEMO-002)示例作品.wmv")] },
    { rowId: "demo|DEMO-003", key: { family: "demo", number: "DEMO-003" }, decision: "move_only", ticked: true, unitId: "u3", targetFolderName: "DEMO-003.示例作品.女優", entries: [unitEntry("u3", "DEMO-003.示例作品.女優")] },
    { rowId: "demo|DEMO-901", key: { family: "demo", number: "DEMO-901" }, decision: "left_out", reason: "several_units", ticked: false, entries: [unitEntry("u9a", "DEMO-901.A"), unitEntry("u9b", "DEMO-901.B")] },
    { rowId: "demo|DEMO-903", key: { family: "demo", number: "DEMO-903" }, decision: "left_out", reason: "name_taken", ticked: false, entries: [videoEntry("v9", "(示例)(DEMO-903)示例作品.wmv")] },
    {
      rowId: "demo|DEMO-911", key: { family: "demo", number: "DEMO-911" }, decision: "left_out", reason: "same_number_different_name", ticked: false, shape: "pair", unitId: "u911", targetFolderName: "DEMO-911.另一个标题.另一个女優",
      entries: [videoEntry("v911", "(示例)(DEMO-911)完全不同的标题.wmv"), unitEntry("u911", "DEMO-911.另一个标题.另一个女優")],
      mismatch: { unitName: "DEMO-911.另一个标题.另一个女優", looseName: "(示例)(DEMO-911)完全不同的标题.wmv", better: { family: "demo", number: "DEMO-921" } },
    },
    {
      rowId: "demo|DEMO-912", key: { family: "demo", number: "DEMO-912" }, decision: "left_out", reason: "same_number_different_name", ticked: false, shape: "pair", unitId: "u912", targetFolderName: "DEMO-912.另一个标题.另一个女優",
      entries: [videoEntry("v912", "(示例)(DEMO-912)完全不同的标题.wmv"), unitEntry("u912", "DEMO-912.另一个标题.另一个女優")],
      mismatch: { unitName: "DEMO-912.另一个标题.另一个女優", looseName: "(示例)(DEMO-912)完全不同的标题.wmv", better: null },
    },
  ];
}

export function fixturePlan(rows: OrganizeRow[], extra: Partial<OrganizePlan> = {}): OrganizePlan {
  const ready = rows.filter((row) => row.decision !== "left_out").length;
  return {
    planId: "plan-1", destinationId: "root-a", allTogether: true,
    total: rows.length, ready, leftOut: rows.length - ready,
    rows, nextCursor: null, notices: [], metadataKept: [], ...extra,
  };
}

export const statusFixture = (run: OrganizeRun | null, extra: Partial<OrganizeStatus> = {}): OrganizeStatus => ({
  seq: 0,
  run,
  counts: { total: 0, done: 0, moved: 0, skipped: 0, failed: 0 },
  currentName: null,
  canUndo: false,
  issues: [],
  issuesTotal: 0,
  undo: { restored: 0, trashedFolders: 0, left: [], leftTotal: 0 },
  ...extra,
});

export const counts = (total: number, done: number, moved: number, failed = 0, skipped = 0) => ({ counts: { total, done, moved, failed, skipped } });

export const runFixture = (status: OrganizeRun["status"], errorCode: string | null = null, extra: Partial<OrganizeRun> = {}): OrganizeRun => ({
  runId: "run-1", planId: "plan-1", status, destinationId: "root-a", allTogether: true,
  createdAt: 1, startedAt: 1, updatedAt: 1, finishedAt: null, errorCode, resumeAt: null, ...extra,
});

export const progressEvent = (status: OrganizeProgress["status"], done: number, total: number, extra: Partial<OrganizeProgress> = {}): OrganizeProgress => ({
  sessionId: SESSION, runId: "run-1", seq: 1, status, total, done, moved: done, skipped: 0, failed: 0, errorCode: null, ...extra,
});

export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

export interface FakePort {
  port: LibraryPort;
  emit: (event: OrganizeProgress) => void;
  plan: OrganizePlan;
  setStatus: (run: OrganizeRun | null, extra?: Partial<OrganizeStatus>) => void;
  nextSeq: () => number;
  storedPlanId: (sessionId?: string) => string | null;
}

export function makePort(options: {
  rows?: OrganizeRow[];
  planExtra?: Partial<OrganizePlan>;
  start?: LibraryPort["organizeStart"];
  status?: OrganizeStatus;
  pageSize?: number;
  onPlan?: (input: { expectedSessionId: string; folderIds: string[]; destinationId: string; allTogether: boolean; planId: string }) => Promise<void> | void;
} = {}): FakePort {
  const handlers = new Set<(event: OrganizeProgress) => void>();
  const rows = options.rows ?? fixtureRows();
  const plan = fixturePlan(rows, options.planExtra);
  let status = options.status ?? statusFixture(null);
  // LIB-B58: monotonic per-process sequence counter that never resets.
  let seqCounter = status.seq;
  let runningUntilEmit = false;
  let planCounter = 0;
  // Core keeps one plan per session; a newer preview ends the older one, whose plan is refused.
  const newestPreview = new Map<string, string>();
  const storedPlans = new Map<string, { planId: string; rows: OrganizeRow[] }>();
  const pageSize = options.pageSize ?? 500;
  const notFound = () => ({ code: "operation_not_found", messageKey: "ipc.operation_not_found", retry: "none" });
  const port = {
    organizePlan: vi.fn(async (input: { expectedSessionId: string; folderIds: string[]; destinationId: string; allTogether: boolean }) => {
      planCounter += 1;
      const planId = planCounter === 1 && options.planExtra?.planId ? options.planExtra.planId : `plan-${planCounter}`;
      newestPreview.set(input.expectedSessionId, planId);
      await options.onPlan?.({ ...input, planId });
      if (newestPreview.get(input.expectedSessionId) !== planId) throw { code: "cancelled", messageKey: "ipc.cancelled", retry: "manual" };
      storedPlans.set(input.expectedSessionId, { planId, rows });
      return {
        ...plan,
        planId,
        destinationId: input.destinationId,
        allTogether: input.allTogether,
        rows: rows.slice(0, pageSize),
        nextCursor: rows.length > pageSize ? String(pageSize) : null,
      };
    }),
    organizePlanPage: vi.fn(async ({ expectedSessionId, planId, cursor, limit }: { expectedSessionId: string; planId: string; cursor?: string | null; limit: number }) => {
      const stored = storedPlans.get(expectedSessionId);
      if (!stored || stored.planId !== planId) throw notFound();
      const start = cursor ? Number(cursor) : 0;
      return { rows: stored.rows.slice(start, start + limit), nextCursor: start + limit < stored.rows.length ? String(start + limit) : null };
    }),
    organizeStart: options.start ?? vi.fn(async ({ expectedSessionId, planId }: { expectedSessionId: string; planId: string }) => {
      const stored = storedPlans.get(expectedSessionId);
      if (!stored || stored.planId !== planId) throw notFound();
      runningUntilEmit = true;
      return { runId: "run-1" };
    }),
    organizeStatus: vi.fn(async () => {
      const seq = Math.max(status.seq, seqCounter);
      if (runningUntilEmit) {
        const base = status.run ?? runFixture("running");
        return { ...status, seq, run: { ...base, status: "running", errorCode: null, resumeAt: null } };
      }
      return { ...status, seq };
    }),
    organizeStop: vi.fn(async () => undefined),
    organizeResume: vi.fn(async () => {
      runningUntilEmit = true;
      return { runId: status.run?.runId ?? "run-1" };
    }),
    organizeUndo: vi.fn(async () => {
      if (status.run) status = { ...status, run: { ...status.run, status: "undoing", errorCode: null, resumeAt: null }, canUndo: false };
      return { runId: status.run?.runId ?? "run-1" };
    }),
    onOrganizeProgress: vi.fn(async (handler: (event: OrganizeProgress) => void) => {
      handlers.add(handler);
      return () => handlers.delete(handler);
    }),
    onScrapeProgress: vi.fn(async () => () => undefined),
    onWriteProgress: vi.fn(async () => () => undefined),
    writeOpsList: vi.fn(async () => []),
    scrapeStatus: vi.fn(async () => ({ jobId: "", total: 0, done: 0, matched: 0, waiting: 0 })),
    scrapeResults: vi.fn(async () => ({ rows: [], nextCursor: null })),
    subtitleStatus: vi.fn(async () => []),
  } as unknown as LibraryPort;
  return {
    port,
    plan,
    emit: (event) => act(() => {
      runningUntilEmit = false;
      seqCounter = Math.max(seqCounter, event.seq);
      for (const handler of handlers) handler(event);
    }),
    setStatus: (run, extra = {}) => {
      seqCounter = Math.max(seqCounter, extra.seq ?? seqCounter);
      status = statusFixture(run, { ...extra, seq: seqCounter });
    },
    nextSeq: () => {
      seqCounter += 1;
      return seqCounter;
    },
    storedPlanId: (sessionId = SESSION) => storedPlans.get(sessionId)?.planId ?? null,
  };
}

export const driveFolder = (id: string, name: string): DriveEntry => ({ id, name, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false });
export const driveVideo = (id: string, name: string): DriveEntry => ({ id, name, kind: "file", category: "video", sizeBytes: 1, modifiedAt: null, starred: false });

export function makeListDirectory(videosIn: string[] = ["root-a"]) {
  return vi.fn(async ({ parentId }: { parentId: string | null }) => ({
    items: parentId === null
      ? [driveFolder("root-a", "影库示例 A"), driveFolder("root-b", "影库示例 B")]
      : videosIn.includes(parentId) ? [driveVideo(`${parentId}-video`, "示例视频.wmv")] : [],
    nextCursor: null,
  }));
}

export function Host({ fake, listDirectory, expose, onRender, sessionId = SESSION }: {
  fake: FakePort;
  listDirectory: ReturnType<typeof makeListDirectory>;
  expose?: (model: OrganizeModel) => void;
  onRender?: () => void;
  sessionId?: string;
}) {
  onRender?.();
  const model = useOrganize(fake.port, sessionId, { listDirectory, resolveFolder: async (id) => ({ name: id, path: `云盘 / ${id}` }) });
  expose?.(model);
  const job = useScrapeJob(fake.port, sessionId, async () => undefined, []);
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  return (
    <>
      <button type="button" data-testid="menu-anchor" onClick={(event) => setAnchor(anchor ? null : event.currentTarget)}>⋯</button>
      <LibraryMenus
        menuAnchor={anchor}
        onCloseMenu={() => setAnchor(null)}
        compactImport={false}
        opsCount={0}
        jobOpen={false}
        onImport={() => undefined}
        onViewProgress={() => undefined}
        onManage={() => undefined}
        onOrganize={() => { setAnchor(null); model.openOrganize(); }}
        organizeActions={model.menuActions.map((action) => ({ ...action, onClick: () => { setAnchor(null); action.onClick(); } }))}
        context={null}
        selectedCount={0}
        onCloseContext={() => undefined}
        actionGroups={[]}
      />
      <ScrapeProgress
        job={job}
        open={model.popoverOpen}
        onOpenChange={model.setPopoverOpen}
        organize={{
          visible: model.progressVisible,
          label: model.progressLabel,
          failed: model.progressFailed,
          panelLabel: text.panel,
          section: <OrganizeRunPanel model={model} />,
        }}
      />
      <OrganizeFlow model={model} sessionId={sessionId} accountKey={ACCOUNT} listDirectory={listDirectory} />
      <OrganizeResultNotice model={model} />
      {model.error && <div role="alert">{model.error}</div>}
    </>
  );
}

export async function openPlan(fake: FakePort, listDirectory = makeListDirectory(), readyCount = 3, onRender?: () => void) {
  let model: OrganizeModel | undefined;
  render(<Host fake={fake} listDirectory={listDirectory} expose={(m) => { model = m; }} onRender={onRender} />);
  await act(async () => {
    await model!.confirmSources([{ id: "root-a", name: "影库示例 A" }, { id: "root-b", name: "影库示例 B" }]);
  });
  await waitFor(() => expect(screen.getByRole("button", { name: text.start(readyCount) })).toBeEnabled());
  return () => model!;
}
