import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { usePreferences } from "../../src/app/hooks/usePreferences";
import { SettingsModal, useSettings, type LiveAppearance, type SettingsApplyStatus, type SettingsPort } from "../../src/features/settings";
import { transparencyToGlassAlphaScale } from "../../src/features/settings/state/helpers";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({ port, onLive }: { port: SettingsPort; onLive?: (a: LiveAppearance) => void }) {
  const settings = useSettings({ port, sessionId: "s1", open: true, onLiveAppearance: onLive });
  return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
}

describe("Settings appearance section", () => {
  it("picks custom wallpaper, handles cancel without changes, and reports invalid wallpaper", async () => {
    const okPort = createSyntheticSettingsPort("default");
    const { rerender } = render(<Harness port={okPort} />);
    await screen.findByRole("button", { name: "外观" });
    fireEvent.click(screen.getByRole("button", { name: "外观" }));

    const customTile = await screen.findByRole("button", { name: "自定义壁纸…" });
    fireEvent.click(customTile);
    await waitFor(() => expect(screen.getByRole("button", { name: "晴空渐变" })).toHaveAttribute("aria-pressed", "true"));

    const invalidPort = createSyntheticSettingsPort("wallpaper-invalid");
    rerender(<Harness port={invalidPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "外观" }));
    fireEvent.click(await screen.findByRole("button", { name: "自定义壁纸…" }));
    await waitFor(() => expect(screen.getByText("未能设置所选图片，请确认图片格式有效。")).toBeInTheDocument());
  });

  it("updates live blur preview, keeps slider focus while saving (M7B-U-06), and rolls back on failure", async () => {
    const onLive = vi.fn();
    const base = createSyntheticSettingsPort("write-fail");
    let resolveUpdate!: (v: SettingsApplyStatus) => void;
    const failPort: SettingsPort = {
      ...base,
      update: () => new Promise((r) => { resolveUpdate = r; }),
    };
    render(<Harness port={failPort} onLive={onLive} />);
    fireEvent.click(await screen.findByRole("button", { name: "外观" }));

    const blurSlider = await screen.findByRole("slider", { name: "背景模糊" });
    blurSlider.focus();
    fireEvent.pointerDown(blurSlider);
    fireEvent.change(blurSlider, { target: { value: "12" } });
    expect(onLive).toHaveBeenLastCalledWith(expect.objectContaining({ blur: 12 }));

    fireEvent.pointerUp(blurSlider, { target: { value: "12" } });
    expect(blurSlider).toHaveAttribute("aria-busy", "true");
    expect(blurSlider).not.toBeDisabled();
    expect(blurSlider).toHaveFocus();

    await act(async () => {
      resolveUpdate({ status: "storage_failed" });
    });
    await waitFor(() => expect(screen.getByText("保存失败，已恢复原设置。")).toBeInTheDocument());
    expect(onLive).toHaveBeenLastCalledWith(expect.objectContaining({ blur: 0 }));
    expect(blurSlider).toHaveFocus();
  });

  it("M7B-U-09: does not re-trigger wallpaper fallback when blur changes", async () => {
    const base = createSyntheticSettingsPort("default");
    const publishFeedback = vi.fn();
    const port: SettingsPort = {
      ...base,
      async get(input) {
        const snap = await base.get(input);
        snap.summary.values["appearance.wallpaper"] = {
          kind: "custom",
          token: "broken",
          displayName: "坏图",
          previewUrl: "broken://img",
        };
        return snap;
      },
    };

    function PrefsHarness() {
      const prefs = usePreferences({ sessionId: "s1", settingsPort: port, publishFeedback });
      return (
        <div>
          <span data-testid="src">{prefs.wallpaperSrc}</span>
          <button type="button" onClick={prefs.handleWallpaperError}>err</button>
          <button type="button" onClick={() => prefs.settings.previewAppearance({ blur: 8 })}>blur</button>
        </div>
      );
    }

    render(<PrefsHarness />);
    await waitFor(() => expect(screen.getByTestId("src")).toHaveTextContent("broken://img"));
    fireEvent.click(screen.getByText("err"));
    expect(publishFeedback).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("src")).not.toHaveTextContent("broken://img");

    fireEvent.click(screen.getByText("blur"));
    expect(screen.getByTestId("src")).not.toHaveTextContent("broken://img");
    expect(publishFeedback).toHaveBeenCalledTimes(1);
  });

  it("maps transparency 0..100 to --glass-alpha-scale with clamping", () => {
    expect(transparencyToGlassAlphaScale(0)).toBe(1.6);
    expect(transparencyToGlassAlphaScale(50)).toBe(1);
    expect(transparencyToGlassAlphaScale(100)).toBe(0.35);
    expect(transparencyToGlassAlphaScale(-20)).toBe(1.6);
    expect(transparencyToGlassAlphaScale(150)).toBe(0.35);
    expect(transparencyToGlassAlphaScale(Number.NaN)).toBe(1);
  });

  it("previews, commits, and reloads appearance.transparency, and disables slider under reduced transparency", async () => {
    const onLive = vi.fn();
    const port = createSyntheticSettingsPort("default");
    const { unmount } = render(<Harness port={port} onLive={onLive} />);
    fireEvent.click(await screen.findByRole("button", { name: "外观" }));

    const slider = await screen.findByRole("slider", { name: "界面透明度" });
    expect(slider).toHaveValue("50");
    expect(slider).not.toBeDisabled();

    fireEvent.pointerDown(slider);
    fireEvent.change(slider, { target: { value: "100" } });
    expect(onLive).toHaveBeenLastCalledWith(expect.objectContaining({ transparency: 100 }));

    fireEvent.pointerUp(slider, { target: { value: "100" } });
    await waitFor(() => expect(slider).not.toHaveAttribute("aria-busy", "true"));
    expect(screen.queryByText("已保存")).toBeNull();
    unmount();

    // Reload with the same synthetic port and verify persisted value
    render(<Harness port={port} onLive={onLive} />);
    fireEvent.click(await screen.findByRole("button", { name: "外观" }));
    const reloadedSlider = await screen.findByRole("slider", { name: "界面透明度" });
    expect(reloadedSlider).toHaveValue("100");

    // Reduced transparency disables the slider and shows the caption
    await act(async () => {
      document.documentElement.setAttribute("data-reduced-transparency", "true");
    });
    await waitFor(() => expect(reloadedSlider).toBeDisabled());
    expect(screen.getByText("已开启系统“降低透明度”，界面透明度不可调整")).toBeInTheDocument();
    document.documentElement.removeAttribute("data-reduced-transparency");
  });

  it("previews and commits the sidebar blur slider", async () => {
    const onLive = vi.fn();
    const port = createSyntheticSettingsPort("default");
    render(<Harness port={port} onLive={onLive} />);
    fireEvent.click(await screen.findByRole("button", { name: "外观" }));

    const slider = await screen.findByRole("slider", { name: "侧栏模糊度" });
    expect(slider).toHaveValue("28");
    fireEvent.pointerDown(slider);
    fireEvent.change(slider, { target: { value: "8" } });
    expect(onLive).toHaveBeenLastCalledWith(expect.objectContaining({ sidebarBlur: 8 }));
    fireEvent.pointerUp(slider, { target: { value: "8" } });
    await waitFor(() => expect(slider).not.toHaveAttribute("aria-busy", "true"));
    expect(screen.queryByText("已保存")).toBeNull();
    expect(slider).toHaveValue("8");
  });
});
