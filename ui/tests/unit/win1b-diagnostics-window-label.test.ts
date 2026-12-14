// WIN-1b: the boot entry registers diagnostics under the window it actually
// runs in. The login window used to log as "workspace".
import { act } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

const boot = vi.hoisted(() => {
  const install = vi.fn();
  const target: Record<string, unknown> = {};
  const commands = new Proxy(target, {
    get(object, property: string) {
      if (!(property in object)) object[property] = vi.fn();
      return object[property];
    },
  });
  return { install, commands, label: { value: "login" } };
});

vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({ label: boot.label.value }),
}));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class FakeChannel {
    onmessage?: (message: unknown) => void;
    constructor(onmessage?: (message: unknown) => void) {
      this.onmessage = onmessage;
    }
  },
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands: boot.commands }));
vi.mock("../../src/ipc/diagnostics", () => ({
  installGlobalDiagnosticsListeners: boot.install,
  logUiDiagnostic: vi.fn(),
}));
vi.mock("../../src/ipc/mainPaint", () => ({
  createMainPaintAnnouncer: () => () => undefined,
}));

describe("WIN-1b diagnostics window label", () => {
  it("win_1b_diagnostics_use_window_label", async () => {
    document.body.innerHTML = '<div id="root"></div>';
    boot.label.value = "login";

    await act(async () => {
      await import("../../src/main");
    });

    expect(boot.install).toHaveBeenCalledExactlyOnceWith("login");
    // The login window must not run the workspace bootstrap either.
    expect(boot.commands.capabilityGet).not.toHaveBeenCalled();
  });
});
