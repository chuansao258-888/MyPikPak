import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SettingsModal, useSettings, type SettingsApplyStatus, type SettingsPort } from "../../src/features/settings";
import { commands } from "../../src/ipc/commands";
import { createSettingsAdapter } from "../../src/ipc/settingsAdapter";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";
import { expectStepsAside } from "./helpers/stepsAside";

afterEach(() => {
  vi.restoreAllMocks();
});

function Harness({ port, onDeleted }: { port: SettingsPort; onDeleted?: (ok: boolean) => void }) {
  const settings = useSettings({ port, sessionId: "s1", open: true, onSubtitleAiDeleted: onDeleted });
  return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
}

const openDownload = async () => {
  fireEvent.click(await screen.findByRole("button", { name: "下载到 PC" }));
};

async function openConfirm() {
  await openDownload();
  fireEvent.click(await screen.findByRole("button", { name: "删除" }));
  return screen.getByRole("dialog", { name: "删除 AI 字幕模型？" });
}

describe("CLI-R2 the command-line switch", () => {
  it("cli_r2_switch_is_off_at_first_last_of_general_optimistic_and_rolls_back", async () => {
    let answer!: (value: SettingsApplyStatus) => void;
    const update = vi.fn(() => new Promise<SettingsApplyStatus>((resolve) => { answer = resolve; }));
    render(<Harness port={{ ...createSyntheticSettingsPort(), update }} />);
    const toggle = await screen.findByRole("switch", { name: "允许命令行控制" });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    const general = [...document.querySelectorAll(".mp-settings-section > *")];
    const rendering = general.findIndex((el) => el.textContent === "渲染与性能");
    expect(general[rendering - 1]).toContainElement(toggle);

    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-checked", "true");
    expect(update).toHaveBeenCalledWith({ expectedSessionId: "s1", key: "cliEnabled", value: { kind: "bool", value: true } });

    await act(async () => { answer({ status: "storage_failed" }); });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    expect(screen.getByText("保存失败，已恢复原设置。")).toBeInTheDocument();
  });

  it("cli_r2_switch_is_shown_off_with_the_generated_key", async () => {
    render(<Harness port={createSyntheticSettingsPort()} />);
    const toggle = await screen.findByRole("switch", { name: "允许命令行控制" });
    expect(toggle).toHaveAttribute("aria-checked", "false");
  });

  it("sai_r13_and_cli_r2_today_bindings_offer_no_storage_port", () => {
    const { settingsPort } = createSettingsAdapter({ operations: [] } as never);
    expect(settingsPort.getSubtitleAiStorage).toBeDefined();
    expect(settingsPort.deleteSubtitleAiParts).toBeDefined();
  });

  it("sai_r13_the_storage_row_reads_the_generated_command", async () => {
    const parts = vi.spyOn(commands, "subtitleAiParts").mockResolvedValue({
      installedBytes: 7.5 * 1024 ** 3,
      folder: "D:\\MyPikPak\\models",
      busy: false,
    });
    const remove = vi.spyOn(commands, "subtitleAiPartsDelete").mockResolvedValue(null);
    const { settingsPort } = createSettingsAdapter({ operations: [] } as never);
    await expect(settingsPort.getSubtitleAiStorage!({ expectedSessionId: "s1" })).resolves.toEqual({
      installedBytes: 7.5 * 1024 ** 3,
      folder: "D:\\MyPikPak\\models",
      busy: false,
    });
    expect(parts).toHaveBeenCalledWith({ expectedSessionId: "s1" });
    await settingsPort.deleteSubtitleAiParts!({ expectedSessionId: "s1" });
    expect(remove).toHaveBeenCalledWith({ expectedSessionId: "s1" });
  });
});

describe("SAI-R13 give the space back", () => {
  it("sai_r13_row_shows_size_and_folder", async () => {
    render(<Harness port={createSyntheticSettingsPort()} />);
    await openDownload();
    expect(await screen.findByText("AI 字幕模型")).toBeInTheDocument();
    expect(screen.getByText("占用 7.5 GB。删除后下次翻译要重新下载。")).toBeInTheDocument();
    expect(screen.getByTitle("D:\\MyPikPak\\models")).toBeInTheDocument();
  });

  it.each(["none", "absent"] as const)("sai_r13_row_is_hidden_when_parts_are_%s", async (saiParts) => {
    const port = createSyntheticSettingsPort("default", { saiParts });
    render(<Harness port={port} />);
    await openDownload();
    await screen.findByText("下载前询问保存位置");
    await act(async () => {});
    expect(screen.queryByText("AI 字幕模型")).toBeNull();
  });

  it.each([["installed", false], ["busy", true]] as const)("sai_r13_dialog_names_a_running_run_when_%s", async (_name, busy) => {
    render(<Harness port={createSyntheticSettingsPort("default", busy ? { saiParts: "busy" } : {})} />);
    const dialog = await openConfirm();
    expect(within(dialog).queryByText(/正在进行的翻译会一起停止/) !== null).toBe(busy);
  });

  it("sai_r13_cancel_keeps_the_settings_open_and_deletes_nothing", async () => {
    const port = createSyntheticSettingsPort();
    const remove = vi.spyOn(port, "deleteSubtitleAiParts");
    render(<Harness port={port} />);
    const dialog = await openConfirm();
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "删除 AI 字幕模型？" })).toBeNull());
    expect(screen.getByText("AI 字幕模型")).toBeInTheDocument();
    expect(remove).not.toHaveBeenCalled();
  });

  it("sai_r13_delete_steps_aside", async () => {
    let reject!: (error: unknown) => void;
    const onDeleted = vi.fn();
    const port: SettingsPort = {
      ...createSyntheticSettingsPort(),
      deleteSubtitleAiParts: () => new Promise<void>((_, no) => { reject = no; }),
    };
    render(<Harness port={port} onDeleted={onDeleted} />);
    const dialog = await openConfirm();
    await expectStepsAside({
      dialogName: "删除 AI 字幕模型？",
      confirm: () => { fireEvent.click(within(dialog).getByRole("button", { name: "删除" })); },
      expectSteppedAside: () => { expect(screen.queryByText("AI 字幕模型")).toBeNull(); },
      fail: async () => { await act(async () => { reject({ code: "storage_failed" }); }); },
      expectAfterFailure: () => {
        expect(screen.getByText("AI 字幕模型")).toBeInTheDocument();
        expect(onDeleted).toHaveBeenCalledWith(false);
      },
    });
  });

  it("sai_r13_delete_tells_success_and_the_row_stays_away", async () => {
    const onDeleted = vi.fn();
    render(<Harness port={createSyntheticSettingsPort()} onDeleted={onDeleted} />);
    const dialog = await openConfirm();
    await act(async () => { fireEvent.click(within(dialog).getByRole("button", { name: "删除" })); });
    expect(onDeleted).toHaveBeenCalledWith(true);
    expect(screen.queryByText("AI 字幕模型")).toBeNull();
  });
});
