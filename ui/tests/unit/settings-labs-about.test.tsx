import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SettingsModal, useSettings, type SettingsPort } from "../../src/features/settings";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({ port }: { port: SettingsPort }) {
  const settings = useSettings({ port, sessionId: "s1", open: true });
  return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
}

describe("Settings labs and about sections", () => {
  it("M7b-R9 hides the labs category while WebDAV has no consumer", async () => {
    const port = createSyntheticSettingsPort("default");
    render(<Harness port={port} />);
    expect(await screen.findByRole("button", { name: "关于与更新" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "实验室功能" })).not.toBeInTheDocument();
    expect(screen.queryByText(/仅提供只读说明/)).not.toBeInTheDocument();
  });

  it("hides checkUpdate button when unavailable and renders update result when available", async () => {
    const base = createSyntheticSettingsPort("default");
    const noUpdatePort: SettingsPort = {
      get: base.get,
      update: base.update,
    };
    const { rerender } = render(<Harness port={noUpdatePort} />);
    fireEvent.click(await screen.findByRole("button", { name: "关于与更新" }));
    expect(await screen.findByText(/0\.7\.0/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "检查更新" })).not.toBeInTheDocument();

    const availPort: SettingsPort = {
      ...base,
      async checkUpdate() {
        return { status: "update_available", currentVersion: "0.7.0", latestVersion: "0.8.0" };
      },
    };
    rerender(<Harness port={availPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "关于与更新" }));
    fireEvent.click(await screen.findByRole("button", { name: "检查更新" }));
    await waitFor(() => expect(screen.getByText(/发现新版本 0\.8\.0/)).toBeInTheDocument());
  });
});
