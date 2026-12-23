import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ClipPopupApp } from "../../src/app/ClipPopupApp";
import type { ClipPopupPayload } from "../../src/domain/clipboard";
import { zhCN } from "../../src/locales/zh-CN";

/** F2: the reused summary window is pinged and reloads its replaced payload. */
const harness = vi.hoisted(() => {
  const listeners = new Set<() => void>();
  const queue: unknown[] = [];
  return {
    queue,
    reset() {
      listeners.clear();
      queue.length = 0;
    },
    notify() {
      for (const listener of listeners) listener();
    },
    subscribe(onUpdated: () => void) {
      listeners.add(onUpdated);
      return () => {
        listeners.delete(onUpdated);
      };
    },
  };
});

vi.mock("../../src/ipc/clipboardAdapter", () => ({
  createClipPopupAdapter: () => ({
    // The queue always resolves the newest payload, like the swapped store.
    load: async () => {
      const payload = harness.queue.length > 1 ? harness.queue.shift() : harness.queue[0];
      return payload ? { payload, sessionId: "s1", accountKey: "acct-s1" } : null;
    },
    createTasks: async () => [],
    listFolders: async () => ({ items: [], nextCursor: null }),
    openMain: async () => undefined,
    subscribePayloadUpdated: harness.subscribe,
    close: () => undefined,
  }),
}));

function payload(itemCount: number): ClipPopupPayload {
  return {
    sessionId: "s1",
    summary: true,
    items: Array.from({ length: itemCount }, (_, index) => ({
      kind: "magnet" as const,
      grantId: `grant-${itemCount}-${index}`,
      fingerprint: `${itemCount}-${index}`.padEnd(40, "0"),
      displayName: `链接 ${itemCount}-${index}`,
    })),
  };
}

afterEach(() => harness.reset());

describe("CLD-POP summary payload update", () => {
  it("cld_pop_summary_payload_update_reloads", async () => {
    harness.queue.push(payload(6), payload(7));
    render(<ClipPopupApp />);
    expect(await screen.findByText(zhCN.clipboard.popupSummaryTitle(6))).toBeTruthy();

    act(() => {
      harness.notify();
    });
    expect(await screen.findByText(zhCN.clipboard.popupSummaryTitle(7))).toBeTruthy();
  });
});
