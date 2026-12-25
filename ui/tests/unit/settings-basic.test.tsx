import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SettingsModal, useSettings, type SettingsApplyStatus, type SettingsPort } from "../../src/features/settings";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({
  port,
  orderSettingGlobal = false,
  viewSettingGlobal = false,
  onToggleOrderGlobal,
  onToggleViewGlobal,
}: {
  port: SettingsPort;
  orderSettingGlobal?: boolean;
  viewSettingGlobal?: boolean;
  onToggleOrderGlobal?: () => void;
  onToggleViewGlobal?: () => void;
}) {
  const settings = useSettings({ port, sessionId: "s1", open: true });
  return (
    <SettingsModal
      open
      port={port}
      settings={settings}
      orderSettingGlobal={orderSettingGlobal}
      viewSettingGlobal={viewSettingGlobal}
      onToggleOrderGlobal={onToggleOrderGlobal}
      onToggleViewGlobal={onToggleViewGlobal}
      onClose={() => {}}
    />
  );
}

describe("Settings basic section", () => {
  it("updates the toggle silently on success (UI-14 T0), keeps focus during save (M7B-U-06), and shows 需重启 on gpu_acceleration", async () => {
    const base = createSyntheticSettingsPort("default");
    let resolveUpdate!: (v: SettingsApplyStatus) => void;
    const port: SettingsPort = {
      ...base,
      update: (input) => {
        if (input.key === "general.prevent_sleep") {
          return new Promise((r) => { resolveUpdate = r; });
        }
        return base.update(input);
      },
    };
    render(<Harness port={port} />);
    const sleepToggle = await screen.findByRole("switch", { name: "传输期间阻止系统休眠" });
    sleepToggle.focus();
    fireEvent.click(sleepToggle);
    expect(sleepToggle).toHaveAttribute("aria-busy", "true");
    expect(sleepToggle).not.toBeDisabled();
    expect(sleepToggle).toHaveFocus();

    await act(async () => {
      resolveUpdate({ status: "applied", value: { kind: "bool", value: false } });
    });
    await waitFor(() => expect(sleepToggle).not.toHaveAttribute("aria-busy", "true"));
    expect(screen.queryByText("已保存")).toBeNull();
    expect(sleepToggle).toHaveAttribute("aria-checked", "false");
    expect(sleepToggle).toHaveFocus();

    const gpuToggle = screen.getByRole("switch", { name: "硬件加速" });
    fireEvent.click(gpuToggle);
    await waitFor(() => expect(screen.getByText("已保存，将在下次启动应用时生效。")).toBeInTheDocument());
  });

  it("M7B-U-04: ignores stale earlier update and rolls back to latest committed value", async () => {
    const base = createSyntheticSettingsPort("default");
    const resolvers: ((v: SettingsApplyStatus) => void)[] = [];
    const port: SettingsPort = {
      ...base,
      update: () => new Promise((r) => { resolvers.push(r); }),
    };

    function HookHarness() {
      const s = useSettings({ port, sessionId: "s1", open: true });
      return (
        <div>
          <span data-testid="val">{String(s.values?.["general.prevent_sleep"])}</span>
          <button type="button" onClick={() => void s.updatePreference("general.prevent_sleep", false)}>set-false</button>
          <button type="button" onClick={() => void s.updatePreference("general.prevent_sleep", true)}>set-true</button>
        </div>
      );
    }

    render(<HookHarness />);
    await waitFor(() => expect(screen.getByTestId("val")).toHaveTextContent("true"));

    fireEvent.click(screen.getByText("set-false"));
    fireEvent.click(screen.getByText("set-true"));
    expect(resolvers).toHaveLength(2);

    // Newer update resolves first and commits `true`
    await act(async () => {
      resolvers[1]!({ status: "applied", value: { kind: "bool", value: true } });
    });
    expect(screen.getByTestId("val")).toHaveTextContent("true");

    // Older update resolves late with failure -> must NOT overwrite or roll back `true`
    await act(async () => {
      resolvers[0]!({ status: "storage_failed" });
    });
    expect(screen.getByTestId("val")).toHaveTextContent("true");
  });

  it("M7B-U-14: late success of superseded first update updates committedValuesRef so second failure rolls back to first value", async () => {
    const base = createSyntheticSettingsPort("default");
    const resolvers: ((v: SettingsApplyStatus) => void)[] = [];
    const port: SettingsPort = {
      ...base,
      update: () => new Promise((r) => { resolvers.push(r); }),
    };

    function HookHarness() {
      const s = useSettings({ port, sessionId: "s1", open: true });
      return (
        <div>
          <span data-testid="val">{String(s.values?.["desktop.launch_at_login"])}</span>
          <button type="button" onClick={() => void s.updatePreference("desktop.launch_at_login", true)}>first-true</button>
          <button type="button" onClick={() => void s.updatePreference("desktop.launch_at_login", false)}>second-false</button>
        </div>
      );
    }

    render(<HookHarness />);
    await waitFor(() => expect(screen.getByTestId("val")).toHaveTextContent("false"));

    fireEvent.click(screen.getByText("first-true"));
    fireEvent.click(screen.getByText("second-false"));
    expect(resolvers).toHaveLength(2);

    // First update succeeds late -> server now has `true`, so committedValuesRef updates to `true`.
    await act(async () => {
      resolvers[0]!({ status: "applied", value: { kind: "bool", value: true } });
    });
    // Second update fails -> must roll back to `true` (not initial `false`).
    await act(async () => {
      resolvers[1]!({ status: "storage_failed" });
    });
    expect(screen.getByTestId("val")).toHaveTextContent("true");
  });

  it("rolls back and shows persistent InlineNotice on os_denied", async () => {
    const port = createSyntheticSettingsPort("os-denied");
    render(<Harness port={port} />);
    const launchToggle = await screen.findByRole("switch", { name: "开机自动启动" });
    expect(launchToggle).toHaveAttribute("aria-checked", "false");
    fireEvent.click(launchToggle);
    await waitFor(() =>
      expect(screen.getByText("系统未允许修改此项，已恢复原设置。")).toBeInTheDocument(),
    );
    expect(launchToggle).toHaveAttribute("aria-checked", "false");
  });

  it("rolls back and shows error on storage_failed", async () => {
    const port = createSyntheticSettingsPort("write-fail");
    render(<Harness port={port} />);
    const magnetToggle = await screen.findByRole("switch", { name: "自动识别剪贴板磁力链接" });
    expect(magnetToggle).toHaveAttribute("aria-checked", "true");
    fireEvent.click(magnetToggle);
    await waitFor(() => expect(screen.getByText("保存失败，已恢复原设置。")).toBeInTheDocument());
    expect(magnetToggle).toHaveAttribute("aria-checked", "true");
  });

  it("DSP-B05: renders 排序偏好 and 视图模式偏好 radio groups with official labels and calls toggles", async () => {
    const port = createSyntheticSettingsPort("default");
    const onToggleOrderGlobal = vi.fn();
    const onToggleViewGlobal = vi.fn();
    render(
      <Harness
        port={port}
        onToggleOrderGlobal={onToggleOrderGlobal}
        onToggleViewGlobal={onToggleViewGlobal}
      />,
    );

    const orderGroup = await screen.findByRole("radiogroup", { name: "排序偏好" });
    const viewGroup = screen.getByRole("radiogroup", { name: "视图模式偏好" });
    expect(orderGroup).toBeInTheDocument();
    expect(viewGroup).toBeInTheDocument();

    const orderFolder = screen.getByRole("radio", { name: "调整排序方式仅针对当前文件夹生效" });
    const orderGlobal = screen.getByRole("radio", { name: "全部文件夹使用相同的排序" });
    expect(orderFolder).toBeChecked();
    expect(orderGlobal).not.toBeChecked();

    const viewFolder = screen.getByRole("radio", { name: "调整视图仅针对当前文件夹生效" });
    const viewGlobal = screen.getByRole("radio", { name: "全部文件夹使用相同的视图模式" });
    expect(viewFolder).toBeChecked();
    expect(viewGlobal).not.toBeChecked();

    fireEvent.click(orderGlobal);
    expect(onToggleOrderGlobal).toHaveBeenCalledTimes(1);

    fireEvent.click(viewGlobal);
    expect(onToggleViewGlobal).toHaveBeenCalledTimes(1);
  });
});
