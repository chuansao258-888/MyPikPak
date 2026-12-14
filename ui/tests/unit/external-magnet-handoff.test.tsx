import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { flushPromises, mountClipboardApp } from "./clipboard-app-harness";

const FIRST = {
  kind: "magnet" as const,
  grantId: "grant-external-1",
  fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
  displayName: "外部磁力一",
};
const SECOND = {
  kind: "magnet" as const,
  grantId: "grant-external-2",
  fingerprint: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
  displayName: "外部磁力二",
};

describe("MAG-1c external magnet handoff", () => {
  it("MAG-1c cold start opens CloudCreateDialog with the pending grant", async () => {
    const app = mountClipboardApp({ pending: [FIRST] });
    await flushPromises();
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledExactlyOnceWith({
      expectedSessionId: "current",
    });
    const dialog = await screen.findByRole("dialog", { name: "粘贴链接或打开种子" });
    expect(dialog).toHaveTextContent("外部磁力一");
    // Handed over for confirmation only, never auto-submitted.
    expect(app.cloudPort.createTasks).not.toHaveBeenCalled();
  });

  it("MAG-1c warm start appends to an open dialog without losing the draft", async () => {
    let notify: (() => void) | undefined;
    const app = mountClipboardApp({
      pending: [FIRST, SECOND],
      subscribeExternalMagnet: (onReceived) => {
        notify = onReceived;
        return () => {
          notify = undefined;
        };
      },
    });
    await flushPromises();
    const dialog = await screen.findByRole("dialog", { name: "粘贴链接或打开种子" });
    expect(dialog).toHaveTextContent("外部磁力一");

    const textarea = screen.getByRole("textbox");
    fireEvent.change(textarea, { target: { value: "https://example.invalid/a.mkv" } });

    // The browser clicks another magnet: the running instance takes it.
    act(() => notify?.());
    await flushPromises();
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(dialog).toHaveTextContent("外部磁力二"));
    // The draft and the first grant stay untouched.
    expect(textarea).toHaveValue("https://example.invalid/a.mkv");
    expect(dialog).toHaveTextContent("外部磁力一");
    expect(app.cloudPort.createTasks).not.toHaveBeenCalled();
  });

  it("MAG-1c empty queue takes nothing and opens nothing", async () => {
    const app = mountClipboardApp({ pending: [] });
    await flushPromises();
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledOnce();
    expect(screen.queryByRole("dialog", { name: "粘贴链接或打开种子" })).not.toBeInTheDocument();
  });
});
