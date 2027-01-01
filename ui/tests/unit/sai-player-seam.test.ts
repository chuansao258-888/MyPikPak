// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { commands } from "../../src/ipc/commands";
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

vi.mock("../../src/ipc/commands", () => ({ commands: {} }));

const WRAPPERS = [
  "subtitleAiSubscribe", "subtitleAiStart", "subtitleAiStop", "subtitleAiRetry", "subtitleAiDownload",
  "subtitleAiDownloadCancel", "subtitleAiPickFile", "subtitleAiPickFolder",
];
const offered = commands as unknown as Record<string, ReturnType<typeof vi.fn>>;

afterEach(() => {
  for (const name of WRAPPERS) delete offered[name];
  channels.length = 0;
});

it("sai_r1_port_exists_only_when_every_command_is_offered", () => {
  for (const name of WRAPPERS) {
    expect(createSubtitleAiPort(), `before ${name}`).toBeUndefined();
    offered[name] = vi.fn(async () => null);
  }
  expect(createSubtitleAiPort()).toBeDefined();
});

it("sai_r1_port_sends_the_fields_of_the_contract_and_closes_its_channel", async () => {
  for (const name of WRAPPERS) offered[name] = vi.fn(async () => null);
  const port = createSubtitleAiPort()!;
  const input = { key: { playbackId: "pb", windowId: "w", generation: 3 }, expectedSessionId: "s" };
  await port.start({ ...input, sourceLang: null, targetLang: "zh", ignoreBattery: true });
  expect(offered.subtitleAiStart).toHaveBeenCalledWith({
    playbackId: "pb", windowId: "w", generation: 3, expectedSessionId: "s",
    sourceLang: null, targetLang: "zh", ignoreBattery: true,
  });
  const thenStart = { sourceLang: "ja", targetLang: "en", ignoreBattery: false };
  await port.download({ ...input, folderGrant: null, thenStart });
  expect(offered.subtitleAiDownload).toHaveBeenCalledWith({
    playbackId: "pb", windowId: "w", generation: 3, expectedSessionId: "s", folderGrant: null, thenStart,
  });
  offered.subtitleAiPickFile = vi.fn(async () => ({ picked: true }));
  await expect(port.pickFile(input)).resolves.toEqual({ picked: true });
  expect(offered.subtitleAiPickFile).toHaveBeenCalledWith({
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
