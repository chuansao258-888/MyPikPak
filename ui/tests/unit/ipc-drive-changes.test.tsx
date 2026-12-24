import { act, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App, type AppProps } from "../../src/app";
import { createDriveAdapter } from "../../src/ipc/driveAdapter";
import type { CapabilitySnapshotDto, DriveChangeDto } from "../../src/ipc/generated/bindings";

type FakeChannel = { onmessage: (event: DriveChangeDto) => void };

/** The host's rule (WindowStreams::replace): one forwarder per window, the newest subscription wins. */
const host = vi.hoisted(() => ({ forwarder: null as { sessionId: string; channel: FakeChannel } | null }));
const commands = vi.hoisted(() => ({
  driveList: vi.fn(), driveSubscribeChanges: vi.fn(), driveDisplayList: vi.fn(), driveListFacet: vi.fn(), driveFacetSnapshot: vi.fn(),
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({ getCurrentWebviewWindow: () => ({ label: "workspace" }) }));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class Channel {
    constructor(public onmessage: (event: DriveChangeDto) => void) {}
  },
}));

const capabilities: CapabilitySnapshotDto = { operations: [] };
const change = (parents: (string | null)[] = [null]): DriveChangeDto => ({ accountScope: "account", parents, facets: [] });
const emit = (event: DriveChangeDto) => host.forwarder?.channel.onmessage(event);
const row = (id: string, name: string) => ({
  id, name, kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false,
});

function renderSignedInApp(sessionId: string, snapshot: CapabilitySnapshotDto) {
  let publish!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  render(<App
    sessionPort={{ startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() }}
    sessionControl={{ attach: (receive) => { publish = receive; return () => undefined; }, retryLogout: vi.fn() }}
    windowLabel="workspace" drivePort={createDriveAdapter(snapshot).drivePort} />);
  act(() => publish({ phase: "authenticated", session: { sessionId, accountLabel: "账号 A" } }));
}

function subscriber(port: ReturnType<typeof createDriveAdapter>["drivePort"], expectedSessionId = "s1") {
  const seen = vi.fn();
  return { seen, dispose: port.subscribeChanges!({ expectedSessionId }, seen) };
}

beforeEach(() => {
  host.forwarder = null;
  commands.driveSubscribeChanges.mockReset().mockImplementation(async (input: { expectedSessionId: string }, channel: FakeChannel) => {
    host.forwarder = { sessionId: input.expectedSessionId, channel };
    return null;
  });
  commands.driveDisplayList.mockReset().mockResolvedValue({ entries: [] });
});

describe("LC-2 drive changes over a host that keeps only the newest channel", () => {
  it("gives every listener every event over one channel", () => {
    const { drivePort } = createDriveAdapter(capabilities);
    const [files, collectionsListing, collectionsPage] = [subscriber(drivePort), subscriber(drivePort), subscriber(drivePort)];
    emit(change(["folder"]));
    for (const { seen } of [files, collectionsListing, collectionsPage]) {
      expect(seen).toHaveBeenCalledExactlyOnceWith(change(["folder"]));
    }
    expect(commands.driveSubscribeChanges).toHaveBeenCalledTimes(1);
  });

  it("keeps the others alive when one disposes, and the last dispose closes the channel", () => {
    const { drivePort } = createDriveAdapter(capabilities);
    const first = subscriber(drivePort);
    const second = subscriber(drivePort);
    second.dispose();
    second.dispose();
    emit(change());
    expect(first.seen).toHaveBeenCalledTimes(1);
    expect(second.seen).not.toHaveBeenCalled();

    first.dispose();
    emit(change());
    expect(first.seen).toHaveBeenCalledTimes(1);

    const later = subscriber(drivePort);
    expect(commands.driveSubscribeChanges).toHaveBeenCalledTimes(2);
    emit(change());
    expect(later.seen).toHaveBeenCalledTimes(1);
  });

  it("isolates a failing listener and one disposed by an earlier listener", () => {
    const { drivePort } = createDriveAdapter(capabilities);
    const removed: { dispose?: () => void } = {};
    const failing = vi.fn(() => {
      removed.dispose?.();
      throw new Error("listener failed");
    });
    drivePort.subscribeChanges!({ expectedSessionId: "s1" }, failing);
    const disposed = subscriber(drivePort);
    removed.dispose = disposed.dispose;
    const last = subscriber(drivePort);
    expect(() => emit(change())).not.toThrow();
    expect(failing).toHaveBeenCalledTimes(1);
    expect(disposed.seen).not.toHaveBeenCalled();
    expect(last.seen).toHaveBeenCalledTimes(1);
  });

  it("opens a new channel for a new session, and a late dispose of the old one leaves it open", () => {
    const { drivePort } = createDriveAdapter(capabilities);
    const old = subscriber(drivePort, "s1");
    const oldChannel = host.forwarder!.channel;
    const next = subscriber(drivePort, "s2");
    expect(host.forwarder!.sessionId).toBe("s2");
    old.dispose();
    oldChannel.onmessage(change());
    emit(change());
    expect(old.seen).not.toHaveBeenCalled();
    expect(next.seen).toHaveBeenCalledTimes(1);
  });

  it("reopens after a rejected subscription and serves the earlier listener too", async () => {
    const { drivePort } = createDriveAdapter(capabilities);
    commands.driveSubscribeChanges.mockRejectedValueOnce({ code: "session_changed", messageKey: "session.changed", retry: "none" });
    const early = subscriber(drivePort);
    await act(async () => undefined);
    const late = subscriber(drivePort);
    expect(commands.driveSubscribeChanges).toHaveBeenCalledTimes(2);
    emit(change());
    expect(early.seen).toHaveBeenCalledTimes(1);
    expect(late.seen).toHaveBeenCalledTimes(1);
  });

  it("refreshes the open folder in the app although the hidden collections listing subscribes last", async () => {
    let uploaded = false;
    commands.driveList.mockReset().mockImplementation(async () => ({
      items: uploaded ? [row("old", "原文件"), row("up", "刚上传.pdf")] : [row("old", "原文件")], nextCursor: null,
    }));
    renderSignedInApp("s1", capabilities);
    expect(await screen.findByRole("option", { name: /原文件/ })).toBeInTheDocument();
    await waitFor(() => expect(host.forwarder).not.toBeNull());

    uploaded = true;
    act(() => { emit(change([null])); });
    expect(await screen.findByRole("option", { name: /刚上传\.pdf/ })).toBeInTheDocument();
  });

  it("LC-R2: one change with recent and starred reads each facet once in the app", async () => {
    commands.driveList.mockReset().mockResolvedValue({ items: [row("old", "原文件")], nextCursor: null });
    commands.driveListFacet.mockReset().mockResolvedValue({ items: [row("old", "原文件")], nextCursor: null });
    commands.driveFacetSnapshot.mockReset().mockResolvedValue({ items: [row("old", "原文件")], nextCursor: null });
    renderSignedInApp("s-facets", { operations: [{ operationId: "drive.list.facet", enabled: true }] } as never);
    expect(await screen.findByRole("option", { name: /原文件/ })).toBeInTheDocument();
    await waitFor(() => expect(host.forwarder).not.toBeNull());
    await waitFor(() => expect(new Set(commands.driveFacetSnapshot.mock.calls.map(([input]) => input.facet)).size).toBe(2));
    await act(async () => undefined);
    expect(commands.driveListFacet).not.toHaveBeenCalled();

    await act(async () => { emit({ accountScope: "account", parents: [], facets: ["recent", "starred"] }); });
    expect(commands.driveListFacet.mock.calls.map(([input]) => input.facet)).toEqual(["recent", "starred"]);
  });
});
