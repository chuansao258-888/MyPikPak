import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, vi } from "vitest";
import { App, type AppProps } from "../../src/app";
import type { DriveEntry, DrivePort } from "../../src/features/files";
import type { SearchPort } from "../../src/features/search";
import type { TrashPort } from "../../src/features/trash";
import type { TransferPort, TransferStateName, TransferTask } from "../../src/features/transfers";
import type { UploadPort } from "../../src/features/uploads";
import { port as transferPortFixture, task as transferTask } from "./transfer-fixture";
import type { SessionPort } from "../../src/features/login";

afterEach(() => {
  vi.useRealTimers();
  vi.clearAllMocks();
});

export const folder: DriveEntry = {
  id: "travel", name: "旅行", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false,
};
export const doc: DriveEntry = {
  id: "doc", name: "说明", kind: "file", category: "doc", sizeBytes: 10, modifiedAt: null, starred: false,
};
const video: DriveEntry = {
  id: "clip", name: "视频", kind: "file", category: "video", sizeBytes: 20, modifiedAt: null, starred: false,
};

export function drivePort(extra: Partial<DrivePort> = {}, items: DriveEntry[] = [folder, doc, video]): DrivePort {
  return { listDirectory: async () => ({ items, nextCursor: null }), ...extra };
}

export function sessionControl() {
  let projection!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  const attach = vi.fn((receive: typeof projection) => {
    projection = receive;
    return () => undefined;
  });
  return {
    attach,
    retryLogout: vi.fn(async () => undefined),
    post: (next: Parameters<typeof projection>[0]) => act(() => projection(next)),
  };
}

export function sessionPort(): SessionPort {
  return { startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn(async () => undefined) };
}

export const snapOf = (tasks: TransferTask[], expectedSessionId = "session-1") =>
  ({ sessionId: expectedSessionId, revision: 1, tasks });

export function queuePort(
  tasks: TransferTask[],
  getSnapshot: TransferPort["getSnapshot"] = vi.fn(async ({ expectedSessionId }) => snapOf(tasks, expectedSessionId)),
): TransferPort {
  return {
    ...transferPortFixture(),
    getSnapshot,
    subscribe: vi.fn(({ expectedSessionId, onEvent }) => {
      onEvent({ kind: "snapshot", ...snapOf(tasks, expectedSessionId) });
      return () => undefined;
    }),
  };
}

export function silentQueuePort(getSnapshot: TransferPort["getSnapshot"]): TransferPort {
  return {
    ...transferPortFixture(),
    getSnapshot,
    subscribe: vi.fn(() => () => undefined),
  };
}

export const tasksFor = (...states: TransferStateName[]) =>
  states.map((state, index) => ({ ...transferTask(state), transferId: `${state}-${index}` })) as TransferTask[];

export function renderApp(options: {
  transferPort?: TransferPort;
  cloudPort?: AppProps["cloudPort"];
  trashPort?: TrashPort;
  uploadPort?: UploadPort;
  drive?: DrivePort;
  searchPort?: SearchPort;
  libraryPort?: AppProps["libraryPort"];
  canListTrash?: boolean;
} = {}) {
  const control = sessionControl();
  const port = sessionPort();
  const view = render(
    <App windowLabel="workspace" sessionPort={port} sessionControl={control}
      transferPort={options.transferPort}
      cloudPort={options.cloudPort} canListCloud={Boolean(options.cloudPort)}
      canDownload={Boolean(options.transferPort)}
      trashPort={options.trashPort}
      uploadPort={options.uploadPort}
      searchPort={options.searchPort}
      libraryPort={options.libraryPort}
      canListTrash={options.canListTrash}
      drivePort={options.drive ?? drivePort()} />,
  );
  control.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号 A" } });
  return { control, port, view };
}

export async function waitForFiles() {
  expect(await screen.findByRole("option", { name: /旅行/ })).toBeInTheDocument();
}

export function logoutButton() {
  return screen.getByRole("button", { name: "退出登录" });
}

export function dialog() {
  return screen.getByRole("dialog");
}

export async function openLogoutDialog() {
  fireEvent.click(logoutButton());
  return screen.findByRole("dialog");
}

export async function selectEntries(count: number) {
  const options = await screen.findAllByRole("option");
  fireEvent.click(options[0]!);
  for (let index = 1; index < count; index += 1) {
    fireEvent.click(options[index]!, { ctrlKey: true });
  }
}

export async function trashEntries(count: number) {
  await selectEntries(count);
  fireEvent.click(await screen.findByRole("button", { name: "移到回收站" }));
}

export const succeeded = (entryIds: string[]) =>
  entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const }));

const announcers = () => [...document.querySelectorAll("div.mp-sr-only[aria-live='polite']")];

export function announcementSpan(text: string): HTMLElement {
  const match = announcers()
    .map((region) => [...region.querySelectorAll("span")].find((span) => span.textContent === text))
    .find(Boolean);
  if (!match) throw new Error(`announcement not found: ${text}`);
  return match;
}

