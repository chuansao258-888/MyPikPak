// WIN-1c / GATE-A1: every callIpc call names its command, so the rolling log
// shows an attribution in `op=` instead of `-`.
import { beforeEach, describe, expect, it, vi } from "vitest";

const logged = vi.hoisted(() => [] as string[]);

vi.mock("../../src/ipc/diagnostics", () => ({
  logUiDiagnostic: (_level: string, _source: string, message: string) => {
    logged.push(message);
  },
}));

import { callIpc, normalizeIpcError } from "../../src/ipc/client";

describe("WIN-1c ACL error logs the command name", () => {
  beforeEach(() => {
    logged.length = 0;
  });

  it("win_1c_acl_error_logs_command_name", async () => {
    await expect(
      callIpc("drive_list_pins", () => Promise.reject("Command drive_list_pins not allowed by ACL")),
    ).rejects.toMatchObject({ code: "permission_denied" });
    expect(logged).toEqual(["code=permission_denied op=drive_list_pins key=ipc.permission_denied"]);

    logged.length = 0;
    await expect(
      callIpc("session_start_login", () => Promise.reject("session_start_login not allowed on window login")),
    ).rejects.toMatchObject({ code: "permission_denied" });
    expect(logged).toEqual(["code=permission_denied op=session_start_login key=ipc.permission_denied"]);
  });

  it("keeps the attributed caller command and normalizes non-ACL errors under it", async () => {
    await expect(
      callIpc("drive_force_sync", () => Promise.reject("Command drive_list_pins not allowed by ACL")),
    ).rejects.toMatchObject({ code: "permission_denied" });
    expect(logged).toEqual(["code=permission_denied op=drive_force_sync key=ipc.permission_denied"]);

    logged.length = 0;
    await expect(
      callIpc("drive_force_sync", () => Promise.reject("internal failure")),
    ).rejects.toMatchObject({ code: "ipc_failed" });
    expect(logged).toEqual(["code=ipc_failed op=drive_force_sync key=ipc.failed"]);

    // The normalized error shape is unchanged by WIN-1c.
    expect(normalizeIpcError("Command drive_list_pins not allowed by ACL")).toEqual({
      code: "permission_denied",
      messageKey: "ipc.permission_denied",
      retry: "none",
    });
  });
});
