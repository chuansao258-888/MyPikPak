import { act, render } from "@testing-library/react";
import { vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import type { ClipboardMagnetHit, ClipboardShareHit } from "../../src/domain/clipboard";
import type { CloudPort } from "../../src/features/cloud-downloads";
import type { DrivePort } from "../../src/features/files";
import type { ClipboardPort } from "../../src/features/clipboard";

export function focusWindow() {
  act(() => {
    window.dispatchEvent(new Event("focus"));
  });
}

export async function flushPromises() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

/** CLIP-3a: the open clipboard modal surfaces (magnet or share). */
export function clipboardBars(): Element[] {
  return [...document.querySelectorAll(".mp-clipboard-dialog")];
}

interface HarnessOptions {
  magnet?: ClipboardMagnetHit | null;
  share?: ClipboardShareHit | null;
  pending?: ClipboardMagnetHit[];
  subscribeExternalMagnet?: (onReceived: () => void) => () => void;
  subscribeOpenCreate?: (onHits: (hits: ClipboardMagnetHit[]) => void) => () => void;
  listFolders?: DrivePort["listFolders"];
}

/** Signed-in workspace with a synthetic clipboard + cloud port (CLIP-2/MAG-1). */
export function mountClipboardApp(options: HarnessOptions = {}) {
  const session = { sessionId: "current", accountLabel: "Synthetic" };
  const pending = [...(options.pending ?? [])];
  const subscribeLinkHit = vi.fn((onHit: (hit: ClipboardMagnetHit) => void) => {
    // R-CLD1: the workspace listens for the Rust detector's event; replay the
    // fixture once on subscribe, as the native listener would.
    if (options.magnet) onHit(options.magnet);
    return () => undefined;
  });
  const clipboardPort: ClipboardPort = {
    readShare: vi.fn(async () => options.share ?? null),
    detectMagnet: vi.fn(async () => options.magnet ?? null),
    takePendingMagnet: vi.fn(async () => pending.shift() ?? null),
    subscribeExternalMagnet: options.subscribeExternalMagnet ?? vi.fn(() => () => undefined),
    subscribeLinkHit,
    subscribeOpenCreate: options.subscribeOpenCreate ?? vi.fn(() => () => undefined),
  };
  const cloudPort: CloudPort = {
    pickTorrent: vi.fn().mockResolvedValue({ cancelled: true, grantId: null, displayName: null }),
    precheck: vi.fn().mockResolvedValue([]),
    createTasks: vi.fn().mockResolvedValue([]),
    reconcileSubmission: vi.fn().mockResolvedValue({ operationId: "op", outcome: "unknown", taskId: null }),
    listTasks: vi.fn().mockResolvedValue({ tasks: [], nextCursor: null, pending: [] }),
    subscribe: vi.fn(() => () => undefined),
    setPolling: vi.fn().mockResolvedValue({ enabled: true }),
    removeTask: vi.fn().mockResolvedValue(true),
    readClipboardMagnet: vi.fn().mockResolvedValue(null),
  };
  const sessionControl: AppProps["sessionControl"] = {
    attach: (receive) => {
      receive({ phase: "authenticated", session });
      return () => undefined;
    },
    resync: vi.fn().mockResolvedValue(undefined),
    retryLogout: vi.fn(),
  };
  const drivePort = {
    listDirectory: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
    listFolders: options.listFolders ?? vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
  };
  render(
    <App
      sessionPort={{ startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() }}
      drivePort={drivePort}
      windowLabel="workspace"
      sessionControl={sessionControl}
      cloudPort={cloudPort}
      canCreateCloud
      canListCloud
      clipboardPort={clipboardPort}
    />,
  );
  return { clipboardPort, cloudPort, drivePort };
}
