import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SettingsModal, useSettings, type SettingsPort } from "../../src/features/settings";
import { zhCN } from "../../src/locales/zh-CN";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({ port }: { port: SettingsPort }) {
  const settings = useSettings({ port, sessionId: "s1", open: true });
  return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
}

describe("Settings about section", () => {
  it("m7b_r10_no_labs_category", async () => {
    const port = createSyntheticSettingsPort("default");
    render(<Harness port={port} />);
    expect(await screen.findByRole("button", { name: "关于" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "实验室功能" })).not.toBeInTheDocument();
  });

  it("lc73_about_section_is_named_about_without_update_check_or_unused_texts", async () => {
    const base = createSyntheticSettingsPort("default");
    const portWithUpdate: SettingsPort = {
      ...base,
      async checkUpdate() {
        return { status: "update_available", currentVersion: "0.7.0", latestVersion: "0.8.0" };
      },
    };
    render(<Harness port={portWithUpdate} />);
    expect(screen.queryByRole("button", { name: "关于与更新" })).not.toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "关于" }));
    expect(await screen.findByText(/0\.7\.0/)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "关于" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "检查更新" })).not.toBeInTheDocument();
    const aboutLocale = zhCN.settings.about as Record<string, unknown>;
    expect(aboutLocale.checkUpdate).toBeUndefined();
    expect(aboutLocale.checkingUpdate).toBeUndefined();
    expect(aboutLocale.upToDate).toBeUndefined();
    expect(aboutLocale.updateAvailable).toBeUndefined();
    expect(aboutLocale.updateError).toBeUndefined();
  });
});
