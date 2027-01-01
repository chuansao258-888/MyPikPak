// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ConfirmDialog } from "../../src/components/ConfirmDialog";
import { PlayerPage } from "../../src/features/player";
import { expectStepsAside } from "./helpers/stepsAside";
import { aiState, deferred, gigabytes, openAiPanel, subtitleAiPlayer } from "./support/subtitleAi";

afterEach(cleanup);

const TITLE = "下载翻译用的模型？";
const dialog = () => screen.getByRole("dialog", { name: TITLE });
const panel = () => screen.getByRole("group", { name: "AI 翻译" });

function renderPlayer(...setup: Parameters<typeof subtitleAiPlayer>) {
  const player = subtitleAiPlayer(...setup);
  render(<PlayerPage {...player.props} />);
  return player;
}

function openDialog() {
  openAiPanel();
  fireEvent.click(screen.getByRole("button", { name: "开始翻译" }));
  return dialog();
}

describe("SAI-R2 download dialog", () => {
  it("sai_r2_download_dialog_steps_aside", async () => {
    const answer = deferred<void>();
    const { ai } = renderPlayer(aiState({ status: "missing" }), { download: vi.fn(() => answer.promise) });
    openDialog();
    await expectStepsAside({
      dialogName: TITLE,
      confirm: () => fireEvent.click(screen.getByRole("button", { name: "下载 7.0 GB" })),
      expectSteppedAside: () => {
        expect(panel()).toHaveTextContent("正在下载模型0.0 / 7.0 GB");
      },
      fail: () => act(async () => { answer.reject({ code: "ipc_failed" }); }),
      expectAfterFailure: () => {
        expect(panel()).toHaveTextContent("模型没能下载，请再试一次");
        expect(screen.getByRole("button", { name: "开始翻译" })).toBeEnabled();
      },
    });
    expect(ai.download).toHaveBeenCalledTimes(1);
    expect(ai.download).toHaveBeenCalledWith(expect.objectContaining({ folderGrant: null, expectedSessionId: "s1" }));
    expect(ai.start).not.toHaveBeenCalled();
  });

  it("sai_r2_dialog_says_what_is_loaded_and_loads_nothing_without_the_press", () => {
    const { ai } = renderPlayer(aiState({ status: "missing" }));
    const card = openDialog();
    for (const text of [
      "这台电脑上没有找到。下载一次，以后所有影片都能用。",
      "把说的话写成文字，99 种语言", "1.5 GB",
      "译成中文，102 种语言", "4.8 GB",
      "用 NVIDIA 显卡加速", "717 MB",
      "一共 7.0 GB，存在 D:\\models。影片的声音和台词不会离开这台电脑。",
    ]) expect(card).toHaveTextContent(text);
    expect(within(card).getAllByRole("button").map((button) => button.textContent))
      .toEqual(["取消", "选择已有的模型…", "下载 7.0 GB"]);
    fireEvent.click(within(card).getByRole("button", { name: "取消" }));
    expect(ai.download).not.toHaveBeenCalled();
    expect(ai.start).not.toHaveBeenCalled();
  });

  it("sai_r2_dialog_outlives_the_panel", () => {
    const { push } = renderPlayer(aiState({ status: "missing" }));
    openDialog();
    expect(screen.queryByRole("dialog", { name: "播放设置" })).not.toBeInTheDocument();
    fireEvent.pointerDown(dialog());
    push(aiState({ status: "missing" }));
    expect(dialog()).toBeInTheDocument();
  });

  it("sai_r2_all_parts_there_asks_nothing", async () => {
    const { ai } = renderPlayer(aiState());
    openAiPanel();
    fireEvent.click(screen.getByRole("button", { name: "开始翻译" }));
    expect(screen.queryByRole("dialog", { name: TITLE })).not.toBeInTheDocument();
    await waitFor(() => expect(ai.start).toHaveBeenCalledWith(expect.objectContaining({
      sourceLang: null, targetLang: "zh", ignoreBattery: false,
    })));
  });

  it("sai_r2_a_download_carries_the_start_and_the_page_sends_none", async () => {
    const { ai, push } = renderPlayer(aiState({ status: "missing" }), { download: vi.fn(async () => undefined) });
    openAiPanel();
    fireEvent.click(screen.getByLabelText("译成"));
    fireEvent.click(screen.getByRole("option", { name: "英语" }));
    fireEvent.click(screen.getByRole("button", { name: "开始翻译" }));
    expect(dialog()).toHaveTextContent("译成英语，102 种语言");
    fireEvent.click(screen.getByRole("button", { name: "下载 7.0 GB" }));
    await waitFor(() => expect(ai.download).toHaveBeenCalledWith(expect.objectContaining({
      folderGrant: null, thenStart: { sourceLang: null, targetLang: "en", ignoreBattery: false },
    })));
    push(aiState({ status: "downloading", doneBytes: gigabytes(3) }));
    expect(panel()).toHaveTextContent("3.0 / 7.0 GB");
    push(aiState());
    push(aiState({}, { status: "queued", targetLang: "en", doneUntilMs: 0, percent: 0 }));
    expect(panel()).toHaveTextContent("马上开始…");
    await act(async () => undefined);
    expect(ai.start).not.toHaveBeenCalled();
    expect(ai.download).toHaveBeenCalledTimes(1);
  });

  it("sai_r9_start_in_spite_of_the_battery_goes_with_the_download", async () => {
    const { ai } = renderPlayer(aiState({ status: "missing" }, { status: "failed", error: "battery", targetLang: "ko" }));
    openAiPanel();
    fireEvent.click(screen.getByRole("button", { name: "仍然开始" }));
    fireEvent.click(screen.getByRole("button", { name: "下载 7.0 GB" }));
    await waitFor(() => expect(ai.download).toHaveBeenCalledWith(expect.objectContaining({
      thenStart: { sourceLang: null, targetLang: "ko", ignoreBattery: true },
    })));
  });

  it("sai_r3_picked_model_is_named_and_the_last_missing_one_starts_the_run", async () => {
    const { ai, push } = renderPlayer(aiState({ status: "missing" }), { pickFile: vi.fn(async () => ({ picked: true })) });
    openDialog();
    fireEvent.click(screen.getByRole("button", { name: "选择已有的模型…" }));
    expect(ai.pickFile).toHaveBeenCalledTimes(1);
    expect(ai.pickFile).toHaveBeenCalledWith(expect.not.objectContaining({ part: expect.anything() }));
    const items = aiState().parts.items;
    push(aiState({
      status: "missing", missingBytes: gigabytes(2.2),
      items: items.map((item) => ({ ...item, present: item.id === "translate", custom: item.id === "translate" })),
    }));
    expect(dialog()).toHaveTextContent("自选模型");
    expect(dialog()).toHaveTextContent("还差一部分");
    expect(screen.getByRole("button", { name: "下载 2.2 GB" })).toBeInTheDocument();
    push(aiState());
    expect(screen.queryByRole("dialog", { name: TITLE })).not.toBeInTheDocument();
    await waitFor(() => expect(ai.start).toHaveBeenCalledTimes(1));
  });

  it("sai_r3_unusable_file_is_told_in_the_dialog", async () => {
    renderPlayer(aiState({ status: "missing" }), { pickFile: vi.fn(async () => { throw { code: "invalid_input" }; }) });
    openDialog();
    fireEvent.click(screen.getByRole("button", { name: "选择已有的模型…" }));
    expect(await within(dialog()).findByText("这个文件不能用，请换一个模型文件")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "下载 7.0 GB" })).toBeEnabled();
  });

  it("sai_r4_too_little_space_is_told_before_the_press", async () => {
    const { ai } = renderPlayer(aiState({ status: "missing", freeBytes: gigabytes(3) }), {
      pickFolder: vi.fn(async () => ({ folderGrant: "grant-1", folder: "E:\\AI", freeBytes: gigabytes(50) })),
    });
    const card = openDialog();
    expect(card).toHaveTextContent("空间不够，还差 4.0 GB。");
    expect(within(card).queryByRole("button", { name: /^下载/ })).not.toBeInTheDocument();
    fireEvent.click(within(card).getByRole("button", { name: "选择其他位置…" }));
    fireEvent.click(await screen.findByRole("button", { name: "下载 7.0 GB" }));
    await waitFor(() => expect(ai.download).toHaveBeenCalledWith(expect.objectContaining({ folderGrant: "grant-1" })));
  });

  it("sai_r2_confirm_dialog_middle_button_is_not_primary_and_leaves_it_open", () => {
    const onSelect = vi.fn();
    const onClose = vi.fn();
    render(
      <ConfirmDialog layout="panel" title="t" confirmLabel="ok" cancelLabel="no" middleAction={{ label: "more", onSelect }}
        onConfirm={() => undefined} onClose={onClose} />,
    );
    const middle = screen.getByRole("button", { name: "more" });
    expect(middle.className).toContain("mp-btn--secondary");
    expect(screen.getByRole("dialog").className).not.toContain("mp-dialog-panel--alert");
    fireEvent.click(middle);
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(onClose).not.toHaveBeenCalled();
  });
});
