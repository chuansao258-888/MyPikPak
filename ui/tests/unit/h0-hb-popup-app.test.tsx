// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { shortcutRegistry } from "../../src/components/shortcuts";
import { afterEach, describe, expect, it, vi } from "vitest";

/** L06: the frameless, always-on-top popup window can always be dismissed. */
const adapter = vi.hoisted(() => ({ close: vi.fn() }));

vi.mock("../../src/ipc/clipboardAdapter", () => ({
  createClipPopupAdapter: () => ({
    load: async () => null,
    createTasks: async () => [],
    listFolders: async () => ({ items: [], nextCursor: null }),
    openMain: async () => undefined,
    subscribePayloadUpdated: () => () => undefined,
    close: adapter.close,
  }),
}));

import { ClipPopupApp } from "../../src/app/ClipPopupApp";

afterEach(() => {
  cleanup();
  adapter.close.mockClear();
});

describe("L06 popup load error", () => {
  it("h0_l06_load_error_has_close_button", async () => {
    render(<ClipPopupApp />);
    expect(await screen.findByRole("alert")).toHaveTextContent("无法读取剪贴板链接");
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(adapter.close).toHaveBeenCalledTimes(1);
  });

  it("h0_l06_load_error_escape_closes", async () => {
    render(<ClipPopupApp />);
    await screen.findByRole("alert");
    await waitFor(() => expect(shortcutRegistry.list()).toContainEqual(
      expect.objectContaining({ id: "clip-popup.escape", scope: "window" }),
    ));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(adapter.close).toHaveBeenCalledTimes(1);
  });
});
