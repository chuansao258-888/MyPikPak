import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useCloudFeed } from "../../src/app/hooks/useCloudFeed";
import type { CloudSnapshot, CloudTask } from "../../src/domain/cloud";
import type { CloudPort } from "../../src/features/cloud-downloads";

const task = (taskId: string, state: CloudTask["state"]): CloudTask =>
  ({ taskId, kind: "url", state, fileName: taskId, sizeBytes: 1, progressPermille: 0, errorCode: null });

function feed(snapshot: Partial<CloudSnapshot> | null) {
  const listTasks = vi.fn();
  const cloudPort = {
    listTasks,
    subscribe: vi.fn(({ onEvent }: Parameters<CloudPort["subscribe"]>[0]) => {
      if (snapshot) {
        onEvent({ sessionId: "session-1", revision: 1, polling: true, unavailable: false, active: [], unresolved: [],
          completedCount: 0, failedCount: 0, transferredBytes: 0, totalBytes: 0, ...snapshot });
      }
      return () => undefined;
    }),
  } as unknown as CloudPort;
  const openSegment = vi.fn();
  const { result } = renderHook(() =>
    useCloudFeed({ sessionId: "session-1", accountKey: "account", cloudPort, canListCloud: true, openSegment }));
  return { result, listTasks, openSegment };
}

it.each<[string, Partial<CloudSnapshot> | null, (string | null)[], string]>([
  ["every new task has already ended", { active: [task("older", "running")] }, ["a", "b"], "completed"],
  ["one of them still runs", { active: [task("b", "running")] }, ["a", "b"], "active"],
  ["the state of one is unknown", { unresolved: [task("a", "outcome_unknown")] }, ["a"], "active"],
  ["one came back without an id", {}, ["a", null], "active"],
  ["the list could not be read", { unavailable: true }, ["a"], "active"],
  ["there is no snapshot yet", null, ["a"], "active"],
])("LC-59 查看云任务 when %s", (_name, snapshot, added, filter) => {
  const { result, listTasks, openSegment } = feed(snapshot);
  expect(openSegment, "a snapshot alone opens nothing").not.toHaveBeenCalled();
  act(() => { result.current.openAddedTasks(added); });
  expect(openSegment).toHaveBeenCalledExactlyOnceWith("cloud", filter);
  expect(listTasks).not.toHaveBeenCalled();
});
