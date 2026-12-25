// Review UI-A, B1 and m4-trash.spec.ts:88. The host follows a restore with its incremental sync, which names
// the folder of the restored row (write_through.rs, restore_entries; changes_since.rs, publish_drive_change).
// The preview simplifies the answers of that folder; see the comment at `trashPort.restore` in ports/assembly.ts.
import { act, renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";

vi.mock("../../preview/fixtures/sources", async () => {
  const { readFileSync } = await import("node:fs");
  const { resolve } = await import("node:path");
  const read = (rel: string) => readFileSync(resolve(import.meta.dirname, "../../../specs/fixtures", rel), "utf8");
  return {
    rawFixtures: {
      driveEntries: read("drive/entries.tsv"), archiveEntries: read("archive/entries.tsv"),
      cloudTasks: read("cloud/tasks.tsv"), trashItems: read("trash/items.tsv"),
    },
  };
});

import { createSyntheticPorts, type PreviewPortsOptions } from "../../preview/scenarios/ports";
import { useDirectoryListing } from "../../src/features/files/hooks/useDirectoryListing";

it("a row restored to a later page of a completely read folder arrives with the drive change", async () => {
  const ports = createSyntheticPorts({ scenario: "m4-writes", baseDelayMs: 0 } as PreviewPortsOptions);
  const sessionId = await new Promise<string>((resolve, reject) => {
    const ignore = () => undefined;
    void ports.sessionPort.startLogin({ kind: "provider", provider: "google" }, {
      onWaitingBrowser: ignore, onCodeSent: ignore, onQrReady: ignore, onQrScanned: ignore, onWaitingScan: ignore, onReturnedToApp: ignore,
      onResult: (result) => result.ok ? resolve(result.session.sessionId) : reject(new Error(result.error.code)),
    }).catch(reject);
  });
  const props = {
    drivePort: ports.drivePort, sessionId, facet: null, pageRef: { current: null }, tailRef: { current: null },
    onSessionChanged: vi.fn(), canList: true, rootResetSignal: 0,
  };
  const { result, rerender } = renderHook(({ contentRevision }) => useDirectoryListing({ ...props, contentRevision }),
    { initialProps: { contentRevision: 0 } });
  const names = () => result.current.state.items.map((item) => item.name);
  await waitFor(() => expect(result.current.state.paginationStatus).toBe("exhausted"));
  const before = names().length;
  const row = (await ports.trashPort!.list({ expectedSessionId: sessionId } as never)).items.find((item) => item.name === "拍摄清单.pdf")!;
  await act(async () => { await ports.trashPort!.restore!({ entryIds: [row.id], expectedSessionId: sessionId, requestId: "r1" } as never); });
  act(() => rerender({ contentRevision: 1 }));
  await waitFor(() => expect(names()).toContain("拍摄清单(1).pdf"));
  expect(names()).toHaveLength(before + 1);
  expect(result.current.state).toMatchObject({ paginationStatus: "exhausted", inFlight: null });
});
