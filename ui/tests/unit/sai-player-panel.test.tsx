// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerPage } from "../../src/features/player";
import { SOURCE_LANGUAGES } from "../../src/features/player/subtitleAi/languages";
import { aiState, deferred, openAiPanel, RUN, subtitleAiPlayer } from "./support/subtitleAi";

afterEach(cleanup);

const panel = () => screen.getByRole("group", { name: "AI 翻译" });
const press = (name: string) => fireEvent.click(within(panel()).getByRole("button", { name }));

function renderPlayer(...setup: Parameters<typeof subtitleAiPlayer>) {
  const player = subtitleAiPlayer(...setup);
  render(<PlayerPage {...player.props} />);
  return player;
}

function choose(label: string, option: string) {
  fireEvent.click(screen.getByLabelText(label));
  fireEvent.click(screen.getByRole("option", { name: option }));
}

describe("SAI player panel", () => {
  it("sai_r1_hidden_while_the_backend_does_not_offer_it", () => {
    const { props } = subtitleAiPlayer(null);
    const view = render(<PlayerPage {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "字幕" }));
    expect(screen.getByRole("button", { name: "AI 翻译" })).toBeInTheDocument();
    view.unmount();
    render(<PlayerPage {...props} playerPort={{ ...props.playerPort!, subtitleAi: undefined }} />);
    fireEvent.click(screen.getByRole("button", { name: "字幕" }));
    expect(screen.queryByRole("button", { name: "AI 翻译" })).not.toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "无字幕" })).toBeInTheDocument();
  });

  it("sai_r1_switch_keeps_the_list_and_shows_both_languages", () => {
    renderPlayer(aiState());
    fireEvent.click(screen.getByRole("button", { name: "字幕" }));
    expect(screen.getByRole("radio", { name: "无字幕" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "AI 翻译" }));
    expect(screen.queryByRole("radio", { name: "无字幕" })).not.toBeInTheDocument();
    expect(screen.getByLabelText("原声")).toHaveTextContent("自动识别");
    expect(screen.getByLabelText("译成")).toHaveTextContent("简体中文");
    expect(panel()).toHaveTextContent("已检测到模型，不用下载");
    expect(new Set(SOURCE_LANGUAGES).size).toBe(99);
  });

  it("sai_r1_remembered_target_comes_in_the_state_and_a_choice_goes_with_the_start", async () => {
    const { ai, push } = renderPlayer({ ...aiState(), target: "en" });
    openAiPanel();
    expect(screen.getByLabelText("译成")).toHaveTextContent("英语");
    choose("译成", "日语");
    push({ ...aiState(), target: "en" });
    expect(screen.getByLabelText("译成")).toHaveTextContent("日语");
    press("开始翻译");
    await waitFor(() => expect(ai.start).toHaveBeenCalledWith(expect.objectContaining({ targetLang: "ja" })));
  });

  it("sai_r1_remembered_target_takes_precedence_over_a_previous_run", () => {
    renderPlayer({ ...aiState({}, { status: "stopped", targetLang: "ja" }), target: "en" });
    openAiPanel();
    expect(screen.getByLabelText("译成")).toHaveTextContent("英语");
  });

  it("sai_r11_start_shows_the_run_before_the_answer_and_rolls_back", async () => {
    const answer = deferred<void>();
    const { ai } = renderPlayer(aiState(), { start: vi.fn(() => answer.promise) });
    openAiPanel();
    choose("原声", "日语");
    press("开始翻译");
    expect(panel()).toHaveTextContent("正在听写…");
    expect(panel()).toHaveTextContent("日语 → 简体中文。翻完会存到视频旁边，下次自动加载。");
    await waitFor(() => expect(ai.start).toHaveBeenCalledWith(expect.objectContaining({ sourceLang: "ja", targetLang: "zh" })));
    await act(async () => { answer.reject({ code: "ipc_failed" }); });
    await waitFor(() => expect(panel()).toHaveTextContent("没能开始翻译，请再试一次"));
    expect(within(panel()).getByRole("button", { name: "开始翻译" })).toBeEnabled();
  });

  it("sai_r11_stop_shows_at_once_ignores_late_progress_and_rolls_back", async () => {
    const answer = deferred<void>();
    const { push } = renderPlayer(aiState({}, RUN), { stop: vi.fn(() => answer.promise) });
    openAiPanel();
    expect(panel()).toHaveTextContent("已翻译到 0:42:1036%");
    press("停止");
    expect(panel()).toHaveTextContent("已停在 0:42:10，翻好的部分还在。");
    expect(within(panel()).getByRole("button", { name: "继续翻译" })).toBeInTheDocument();
    push(aiState({}, { ...RUN, percent: 37 }));
    expect(panel()).toHaveTextContent("已停在");
    await act(async () => { answer.reject({ code: "ipc_failed" }); });
    await waitFor(() => expect(panel()).toHaveTextContent("没能停止，翻译还在继续"));
    expect(panel()).toHaveTextContent("37%");
  });

  it("sai_r11_stop_right_after_start_is_sent_second", async () => {
    const started = deferred<void>();
    const { ai } = renderPlayer(aiState(), { start: vi.fn(() => started.promise) });
    openAiPanel();
    press("开始翻译");
    press("停止");
    await waitFor(() => expect(ai.start).toHaveBeenCalledTimes(1));
    expect(ai.stop).not.toHaveBeenCalled();
    await act(async () => { started.resolve(); });
    await waitFor(() => expect(ai.stop).toHaveBeenCalledTimes(1));
  });

  it("sai_r11_cancel_download_shows_at_once_and_rolls_back", async () => {
    const answer = deferred<void>();
    renderPlayer(aiState({ status: "downloading", doneBytes: 2.1 * 1024 ** 3 }), { cancelDownload: vi.fn(() => answer.promise) });
    openAiPanel();
    expect(panel()).toHaveTextContent("正在下载模型2.1 / 7.0 GB");
    expect(panel()).toHaveTextContent("可以关掉播放器，下载会接着进行。");
    press("取消下载");
    expect(within(panel()).getByRole("button", { name: "开始翻译" })).toBeInTheDocument();
    await act(async () => { answer.reject({ code: "ipc_failed" }); });
    await waitFor(() => expect(panel()).toHaveTextContent("没能取消，下载还在继续"));
    expect(within(panel()).getByRole("button", { name: "取消下载" })).toBeInTheDocument();
  });

  it("sai_r3_start_pressed_while_checking_goes_on_by_itself", async () => {
    const { ai, push } = renderPlayer(aiState({ status: "checking" }));
    openAiPanel();
    expect(panel()).toHaveTextContent("正在查找模型…");
    press("开始翻译");
    expect(panel()).toHaveTextContent("马上开始…");
    expect(ai.start).not.toHaveBeenCalled();
    push(aiState());
    await waitFor(() => expect(ai.start).toHaveBeenCalledTimes(1));
  });

  it("sai_r3_start_pressed_while_checking_yields_to_a_download_under_way", async () => {
    const { ai, push } = renderPlayer(aiState({ status: "checking" }));
    openAiPanel();
    press("开始翻译");
    push(aiState({ status: "downloading" }));
    expect(panel()).toHaveTextContent("正在下载模型");
    push(aiState());
    await act(async () => undefined);
    expect(ai.start).not.toHaveBeenCalled();
  });

  it("sai_r4_broken_download_goes_on_with_retry", async () => {
    const { ai } = renderPlayer(aiState({ status: "failed", error: "network" }));
    openAiPanel();
    expect(panel()).toHaveTextContent("下载中断，已下载的部分还在");
    press("重试");
    expect(panel()).toHaveTextContent("正在下载模型");
    await waitFor(() => expect(ai.download).toHaveBeenCalledWith(expect.objectContaining({
      folderGrant: null, thenStart: { sourceLang: null, targetLang: "zh", ignoreBattery: false },
    })));
  });

  it("sai_r4_download_that_breaks_off_unseen_is_told_in_the_player", () => {
    const { push } = renderPlayer(aiState({ status: "downloading" }));
    push(aiState({ status: "failed", error: "network" }));
    expect(screen.getByText("模型没能下载，请再试一次")).toBeInTheDocument();
  });

  it("sai_r6_failed_upload_offers_retry", async () => {
    const answer = deferred<void>();
    const { ai } = renderPlayer(aiState({}, { status: "failed", error: "upload" }), { retry: vi.fn(() => answer.promise) });
    openAiPanel();
    expect(panel()).toHaveTextContent("字幕没能存到云盘");
    press("重试");
    expect(panel()).toHaveTextContent("正在存到视频旁边…");
    expect(within(panel()).getByRole("progressbar")).toHaveAttribute("aria-valuenow", "100");
    await waitFor(() => expect(ai.retry).toHaveBeenCalledTimes(1));
    expect(ai.start).not.toHaveBeenCalled();
    await act(async () => { answer.reject({ code: "ipc_failed" }); });
    await waitFor(() => expect(panel()).toHaveTextContent("字幕还是没能存到云盘"));
  });

  it("sai_r6_done_names_the_file_and_a_share_keeps_it_here", () => {
    renderPlayer(aiState({}, { status: "done", fileName: "movie.zh.srt" }));
    expect(openAiPanel()).toHaveTextContent("字幕已生成已存到视频旁边：movie.zh.srt");
    expect(within(panel()).getByRole("button", { name: "重新翻译" })).toBeInTheDocument();
    cleanup();
    renderPlayer(aiState({}, RUN), {}, true);
    expect(openAiPanel()).toHaveTextContent("视频来自分享，字幕只留在这台电脑上。");
  });

  it("sai_r7_list_has_the_way_back_to_the_ai_subtitle", async () => {
    const { props } = subtitleAiPlayer(aiState({}, { status: "stopped" }));
    const select = vi.fn(async () => undefined);
    const item = { candidateId: "ai:zh", label: "AI", lang: "zh", forced: false, selected: false, notice: null };
    render(<PlayerPage {...props} playerPort={{
      ...props.playerPort!,
      subtitleCandidates: async () => ({ origin: "user", groups: [{ source: "ai", items: [item] }] }),
      selectSubtitleCandidate: select,
    }} />);
    fireEvent.click(screen.getByRole("button", { name: "字幕" }));
    const group = await screen.findByRole("group", { name: "AI 字幕" });
    fireEvent.click(within(group).getByRole("radio", { name: "简体中文（AI 翻译）" }));
    expect(select).toHaveBeenCalledWith(expect.objectContaining({ candidateId: "ai:zh" }));
  });

  it("sai_r9_battery_says_why_and_starts_anyway", async () => {
    const { ai } = renderPlayer(aiState({}, { status: "failed", error: "battery" }));
    openAiPanel();
    expect(panel()).toHaveTextContent("电量低于 30%，先接上电源");
    press("仍然开始");
    await waitFor(() => expect(ai.start).toHaveBeenCalledWith(expect.objectContaining({ ignoreBattery: true })));
  });

  it("sai_r9_slow_run_says_why", () => {
    renderPlayer(aiState({ nvidia: false }, { ...RUN, slow: true }));
    expect(openAiPanel()).toHaveTextContent("这台电脑没有 NVIDIA 显卡，听写会比较慢。");
    cleanup();
    renderPlayer(aiState({}, { ...RUN, slow: true }));
    expect(openAiPanel()).toHaveTextContent("显存不够，一部分由处理器翻译，会比较慢。");
  });

  it("sai_r12_opening_again_shows_the_running_state", () => {
    renderPlayer(aiState({}, { ...RUN, status: "waiting" }));
    fireEvent.click(screen.getByRole("button", { name: "字幕" }));
    expect(panel()).toHaveTextContent("等待中，稍后自动继续");
  });

  it("sai_r1_lost_connection_can_be_tried_again", async () => {
    const { ai, loseConnection } = renderPlayer(null);
    openAiPanel();
    await loseConnection();
    expect(panel()).toHaveTextContent("读不到翻译的进度");
    press("重试");
    expect(ai.subscribe).toHaveBeenCalledTimes(2);
  });
});
