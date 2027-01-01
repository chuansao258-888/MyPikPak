// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { commands } from "../../src/ipc/commands";
import { createViewerPlaybackAdapter } from "../../src/ipc/playbackAdapter";
import { createSubtitleAiPort } from "../../src/ipc/subtitleAiPlayerSeam";
import { aiState } from "./support/subtitleAi";

const channels: { onmessage: (state: unknown) => void }[] = [];

vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage: (state: unknown) => void;
    constructor(onmessage: (state: unknown) => void) {
      this.onmessage = onmessage;
      channels.push(this);
    }
  },
}));

afterEach(() => {
  vi.restoreAllMocks();
  channels.length = 0;
});

it("sai_r1_port_exists_only_when_every_command_is_offered", () => {
  expect(createSubtitleAiPort()).toBeDefined();
  expect(createViewerPlaybackAdapter().playerPort.subtitleAi).toBeDefined();
});

it("sai_r1_port_sends_the_fields_of_the_contract_and_closes_its_channel", async () => {
  const start = vi.spyOn(commands, "subtitleAiStart").mockResolvedValue(null);
  const download = vi.spyOn(commands, "subtitleAiDownload").mockResolvedValue(null);
  const pickFile = vi.spyOn(commands, "subtitleAiPickFile").mockResolvedValue({ picked: true });
  vi.spyOn(commands, "subtitleAiSubscribe").mockResolvedValue(null);
  const port = createSubtitleAiPort();
  const input = { key: { playbackId: "pb", windowId: "w", generation: 3 }, expectedSessionId: "s" };
  await port.start({ ...input, sourceLang: null, targetLang: "zh", ignoreBattery: true });
  expect(start).toHaveBeenCalledWith({
    playbackId: "pb", windowId: "w", generation: 3, expectedSessionId: "s",
    sourceLang: null, targetLang: "zh", ignoreBattery: true,
  });
  const thenStart = { sourceLang: "ja", targetLang: "en", ignoreBattery: false };
  await port.download({ ...input, folderGrant: null, thenStart });
  expect(download).toHaveBeenCalledWith({
    playbackId: "pb", windowId: "w", generation: 3, expectedSessionId: "s", folderGrant: null, thenStart,
  });
  await expect(port.pickFile(input)).resolves.toEqual({ picked: true });
  expect(pickFile).toHaveBeenCalledWith({
    playbackId: "pb", windowId: "w", generation: 3, expectedSessionId: "s",
  });

  const onState = vi.fn();
  const close = port.subscribe(input, onState, vi.fn());
  channels[0]!.onmessage(aiState());
  expect(onState).toHaveBeenCalledWith(aiState());
  close();
  channels[0]!.onmessage(aiState());
  expect(onState).toHaveBeenCalledTimes(1);
});

it("sai_ipc_the_player_port_sends_the_key_and_the_session", async () => {
  const start = vi.spyOn(commands, "subtitleAiStart").mockResolvedValue(null);
  const stop = vi.spyOn(commands, "subtitleAiStop").mockResolvedValue(null);
  const subscribe = vi.spyOn(commands, "subtitleAiSubscribe").mockResolvedValue(null);
  const { playerPort } = createViewerPlaybackAdapter();
  const input = { key: { playbackId: "pb-1", windowId: "viewer-a", generation: 2 }, expectedSessionId: "sess-9" };
  expect(playerPort.subtitleAi).toBeDefined();
  await playerPort.subtitleAi!.start({ ...input, sourceLang: "ja", targetLang: "zh", ignoreBattery: false });
  expect(start).toHaveBeenCalledWith({
    playbackId: "pb-1", windowId: "viewer-a", generation: 2, expectedSessionId: "sess-9",
    sourceLang: "ja", targetLang: "zh", ignoreBattery: false,
  });
  await playerPort.subtitleAi!.stop(input);
  expect(stop).toHaveBeenCalledWith({
    playbackId: "pb-1", windowId: "viewer-a", generation: 2, expectedSessionId: "sess-9",
  });
  playerPort.subtitleAi!.subscribe(input, vi.fn(), vi.fn());
  expect(subscribe).toHaveBeenCalledWith(
    { playbackId: "pb-1", windowId: "viewer-a", generation: 2, expectedSessionId: "sess-9" },
    expect.anything(),
  );
});
