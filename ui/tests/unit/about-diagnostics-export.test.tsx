import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  SettingsModal,
  useSettings,
  type DiagnosticsExportResult,
  type SettingsPort,
} from "../../src/features/settings";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({ port }: { port: SettingsPort }) {
  const settings = useSettings({ port, sessionId: "s1", open: true });
  return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makePort(exportImpl: () => Promise<DiagnosticsExportResult>): SettingsPort {
  const base = createSyntheticSettingsPort("default");
  return { ...base, exportDiagnosticsBundle: exportImpl };
}

async function openAbout(port: SettingsPort) {
  render(<Harness port={port} />);
  fireEvent.click(await screen.findByRole("button", { name: "关于与更新" }));
  return screen.findByRole("button", { name: "导出诊断包" });
}

describe("About diagnostics bundle export", () => {
  it("shows 导出中 in the same frame and the folder name after success", async () => {
    const pending = deferred<DiagnosticsExportResult>();
    const button = await openAbout(makePort(() => pending.promise));

    fireEvent.click(button);
    const busy = screen.getByRole("button", { name: "导出中…" });
    expect(busy).toBeDisabled();

    pending.resolve({ folderLabel: "MyPikPak-诊断-20261216-120000" });
    expect(await screen.findByText(/MyPikPak-诊断-20261216-120000/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "导出诊断包" })).not.toBeDisabled();
  });

  it("renders export button when port only provides exportDiagnosticsBundle", async () => {
    const base = createSyntheticSettingsPort("default");
    const port: SettingsPort = {
      ...base,
      openLogsDir: undefined,
      setDebugLogging: undefined,
      exportDiagnosticsBundle: async () => ({
        folderLabel: "MyPikPak-诊断-20261216-120000",
      }),
    };
    const button = await openAbout(port);
    expect(button).toBeInTheDocument();
  });

  it("ignores repeated clicks while export is in flight", async () => {
    const pending = deferred<DiagnosticsExportResult>();
    let calls = 0;
    const port = makePort(() => {
      calls += 1;
      return pending.promise;
    });
    const button = await openAbout(port);

    fireEvent.click(button);
    const busy = screen.getByRole("button", { name: "导出中…" });
    expect(busy).toBeDisabled();
    fireEvent.click(busy);
    expect(calls).toBe(1);

    pending.resolve({ folderLabel: "MyPikPak-诊断-20261216-120000" });
    expect(await screen.findByText(/MyPikPak-诊断-20261216-120000/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "导出诊断包" })).not.toBeDisabled();
    expect(calls).toBe(1);
  });

  it("rolls back the pending state and clears the previous label on failure", async () => {
    const first = deferred<DiagnosticsExportResult>();
    let call = 0;
    const port = makePort(() => {
      call += 1;
      return call === 1 ? first.promise : Promise.reject(new Error("disk full"));
    });
    const button = await openAbout(port);

    fireEvent.click(button);
    expect(screen.getByRole("button", { name: "导出中…" })).toBeDisabled();
    first.resolve({ folderLabel: "MyPikPak-诊断-20261216-120001" });
    expect(await screen.findByText(/MyPikPak-诊断-20261216-120001/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "导出诊断包" }));
    expect(screen.getByRole("button", { name: "导出中…" })).toBeDisabled();
    expect(screen.queryByText(/MyPikPak-诊断-20261216-120001/)).not.toBeInTheDocument();

    expect(await screen.findByText("导出诊断包失败，请稍后重试。")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "导出诊断包" })).not.toBeDisabled();
    expect(screen.queryByText(/MyPikPak-诊断-20261216-120001/)).not.toBeInTheDocument();
  });
});
