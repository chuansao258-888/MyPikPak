import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { TransfersPage, type TransferTask } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

it("only offers recovery appropriate to each upload row", async () => {
  const upload = (id: string, code: string, retry: "manual" | "none" | "reconcile", state: TransferTask["state"] = "failed"): TransferTask => ({
    ...task(state), transferId: id, queueKind: "upload", name: id,
    error: { code, messageKey: code === "restarted" ? "upload.restarted" : `upload.${code}`, retry },
  });
  const rows = [
    upload("changed.bin", "source_changed", "none"),
    upload("unknown.bin", "outcome_unknown", "reconcile"),
    upload("checkpoint.bin", "checkpoint_rejected", "manual"),
    upload("paused.bin", "restarted", "manual", "paused"),
  ];
  const source = port();
  const control = vi.fn().mockResolvedValue({ snapshot: snapshot(2, ...rows), skippedCount: 0 });
  source.controlTask = control;
  const reconcile = vi.fn().mockResolvedValue({ outcome: "unknown" });
  const reselect = vi.fn();
  const update = vi.fn();
  source.subscribe = ({ onEvent }) => {
    update.mockImplementation(onEvent);
    onEvent({ kind: "snapshot", ...snapshot(1, ...rows) });
    return vi.fn();
  };
  render(<TransfersPage sessionId="session-1" queueKind="upload" canUpload transferPort={source}
    onReselectUpload={reselect} onReconcileUpload={reconcile}
    onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);
  const user = userEvent.setup();
  expect(screen.queryByRole("button", { name: /重试 (changed|unknown)/ })).toBeNull();
  expect(screen.getByText(/继续时会复核本地源并重新探测/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "重新选择此项 changed.bin" }));
  expect(reselect).toHaveBeenCalledWith(rows[0]);
  await user.click(screen.getByRole("button", { name: "核对状态 unknown.bin" }));
  expect(reconcile).toHaveBeenCalledExactlyOnceWith("unknown.bin");
  expect(await screen.findByText("上传结果仍待核对。")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "重试失败项" }));
  expect(control).toHaveBeenCalledExactlyOnceWith({
    action: "retry", transferIds: ["checkpoint.bin"], expectedSessionId: "session-1",
  });
  act(() => update({ kind: "snapshot", ...snapshot(5, { ...rows[1]!, state: "completed", error: undefined }) }));
  expect(screen.queryByRole("button", { name: "核对状态 unknown.bin" })).toBeNull();
});
