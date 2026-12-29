import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useLocalPins } from "../../src/features/files/hooks/useLocalPins";
import type { DriveChangeEvent, DrivePort, LocalPin } from "../../src/features/files";

const firstPin: LocalPin = {
  entryId: "user-pin",
  parentId: null,
  name: "用户文件夹",
  entryKind: "folder",
  category: "folder",
  pinnedAt: 10,
};

const sharedPin: LocalPin = {
  entryId: "shared",
  parentId: null,
  name: "Pack From Shared",
  entryKind: "folder",
  category: "folder",
  pinnedAt: 2,
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

function basePort(overrides: Partial<DrivePort>): DrivePort {
  return {
    listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })),
    ...overrides,
  };
}

it("lc113_the_pins_are_drawn_before_the_defaults_are_asked_for", async () => {
  const load = deferred<LocalPin[]>();
  const seenAtApply: string[][] = [];
  const applyDefaultPins = vi.fn(async () => {
    seenAtApply.push(screen.queryAllByTestId("pin").map((element) => element.textContent ?? ""));
    return { changed: false, pending: true };
  });
  const listPins = vi.fn(() => load.promise);
  const port = basePort({ listPins, applyDefaultPins });
  function Pins() {
    const { pins } = useLocalPins("session-a", port);
    return <>{pins.map((pin) => <span data-testid="pin" key={pin.entryId}>{pin.entryId}</span>)}</>;
  }
  const view = render(<Pins />);

  expect(applyDefaultPins).not.toHaveBeenCalled();
  await act(async () => {
    load.resolve([firstPin]);
    await load.promise;
  });
  await waitFor(() => expect(applyDefaultPins).toHaveBeenCalledTimes(1));
  expect(seenAtApply).toEqual([["user-pin"]]);
  expect(listPins).toHaveBeenCalledTimes(1);

  view.rerender(<Pins />);
  await act(async () => undefined);
  expect(applyDefaultPins).toHaveBeenCalledTimes(1);
});

it("lc113_changed_reads_the_pins_again", async () => {
  const listPins = vi.fn()
    .mockResolvedValueOnce([firstPin])
    .mockResolvedValueOnce([firstPin, sharedPin]);
  const applyDefaultPins = vi.fn(async () => ({ changed: true, pending: false }));
  const port = basePort({ listPins, applyDefaultPins });

  const { result } = renderHook(() => useLocalPins("session-b", port));

  await waitFor(() => expect(applyDefaultPins).toHaveBeenCalledTimes(1));
  await waitFor(() => expect(listPins).toHaveBeenCalledTimes(2));
  await waitFor(() => {
    expect(result.current.pins.map((pin) => pin.entryId)).toEqual(["user-pin", "shared"]);
  });
});

it("lc113_a_failure_keeps_the_pins", async () => {
  const listPins = vi.fn(async () => [firstPin]);
  const applyDefaultPins = vi.fn(async () => {
    throw new Error("offline");
  });
  const onWriteError = vi.fn();
  const port = basePort({ listPins, applyDefaultPins });

  const { result } = renderHook(() => useLocalPins("session-c", port, onWriteError));

  await waitFor(() => expect(applyDefaultPins).toHaveBeenCalledTimes(1));
  await act(async () => undefined);
  expect(result.current.pins).toEqual([firstPin]);
  expect(listPins).toHaveBeenCalledTimes(1);
  expect(onWriteError).not.toHaveBeenCalled();
});

it("lc113_a_root_change_asks_again_while_a_folder_is_missing", async () => {
  let onChange: ((event: DriveChangeEvent) => void) | undefined;
  const listPins = vi.fn().mockResolvedValueOnce([firstPin]).mockResolvedValueOnce([firstPin, sharedPin]);
  const applyDefaultPins = vi.fn().mockResolvedValueOnce({ changed: false, pending: true }).mockResolvedValueOnce({ changed: true, pending: false });
  const subscribeChanges = vi.fn((_input: { expectedSessionId: string }, listener: (event: DriveChangeEvent) => void) => { onChange = listener; return () => undefined; });
  const port = basePort({ listPins, applyDefaultPins, subscribeChanges });
  const { result } = renderHook(() => useLocalPins("session-d", port));
  await waitFor(() => expect(applyDefaultPins).toHaveBeenCalledTimes(1));
  expect(subscribeChanges).toHaveBeenCalledWith({ expectedSessionId: "session-d" }, expect.any(Function));
  await act(async () => { onChange?.({ accountScope: "synthetic-a", parents: ["folder"], facets: [] }); });
  expect(applyDefaultPins).toHaveBeenCalledTimes(1);
  await act(async () => { onChange?.({ accountScope: "synthetic-a", parents: [null], facets: [] }); });
  await waitFor(() => expect(applyDefaultPins).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(result.current.pins).toEqual([firstPin, sharedPin]));
  await act(async () => { onChange?.({ accountScope: "synthetic-a", parents: [null], facets: [] }); });
  expect(applyDefaultPins).toHaveBeenCalledTimes(2);
  expect(listPins).toHaveBeenCalledTimes(2);
});

it("lc113_an_event_during_an_ask_leads_to_one_more", async () => {
  let onChange: ((event: DriveChangeEvent) => void) | undefined;
  const answer = deferred<{ changed: boolean; pending: boolean }>();
  const applyDefaultPins = vi.fn().mockReturnValueOnce(answer.promise).mockResolvedValueOnce({ changed: false, pending: false });
  const port = basePort({ listPins: vi.fn(async () => []), applyDefaultPins, subscribeChanges: (_input, listener) => { onChange = listener; return () => undefined; } });
  renderHook(() => useLocalPins("session-e", port));
  await waitFor(() => expect(applyDefaultPins).toHaveBeenCalledTimes(1));
  await act(async () => { onChange?.({ accountScope: "synthetic-a", parents: [null], facets: [] }); onChange?.({ accountScope: "synthetic-a", parents: [null], facets: [] }); });
  expect(applyDefaultPins).toHaveBeenCalledTimes(1);
  await act(async () => { answer.resolve({ changed: false, pending: false }); await answer.promise; });
  await waitFor(() => expect(applyDefaultPins).toHaveBeenCalledTimes(2));
});
