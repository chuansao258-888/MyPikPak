import type { SubtitleAiPort, SubtitleAiRequest, SubtitleAiRun, SubtitleAiState } from "../../src/features/player";

export const SUBTITLE_AI_SCENARIOS = [
  "player-ai-checking",
  "player-ai-ready",
  "player-ai-missing",
  "player-ai-partly",
  "player-ai-no-space",
  "player-ai-downloading",
  "player-ai-download-failed",
  "player-ai-running",
  "player-ai-slow",
  "player-ai-waiting",
  "player-ai-uploading",
  "player-ai-done",
  "player-ai-stopped",
  "player-ai-upload-failed",
  "player-ai-battery",
  "player-ai-start-refused",
] as const;

export type PreviewSubtitleAiScenario = (typeof SUBTITLE_AI_SCENARIOS)[number];

export function isSubtitleAiScenario(value: string): value is PreviewSubtitleAiScenario {
  return (SUBTITLE_AI_SCENARIOS as readonly string[]).includes(value);
}

const LISTEN_BYTES = 1_624_555_275;
const TRANSLATE_BYTES = 5_145_531_232;
const ENGINE_BYTES = 768_000_000;
const TOTAL_BYTES = LISTEN_BYTES + TRANSLATE_BYTES + ENGINE_BYTES;
const FOLDER = "D:\\MyPikPak\\models";

const RUN: SubtitleAiRun = {
  runId: "preview-run-1",
  status: "translating",
  sourceLang: "ja",
  targetLang: "zh",
  doneUntilMs: 2_530_000,
  percent: 36,
  slow: false,
  fileName: null,
  error: null,
};

function missing(state: SubtitleAiState): SubtitleAiState {
  return {
    ...state,
    parts: {
      ...state.parts,
      status: "missing",
      items: state.parts.items.map((item) => ({ ...item, present: false })),
      missingBytes: TOTAL_BYTES,
      doneBytes: 0,
    },
  };
}

const READY: SubtitleAiState = {
  target: "zh",
  run: null,
  parts: {
    status: "ready",
    items: [
      { id: "listen", bytes: LISTEN_BYTES, present: true, custom: false },
      { id: "translate", bytes: TRANSLATE_BYTES, present: true, custom: false },
      { id: "engine", bytes: ENGINE_BYTES, present: true, custom: false },
    ],
    totalBytes: TOTAL_BYTES,
    missingBytes: 0,
    doneBytes: TOTAL_BYTES,
    freeBytes: 200_000_000_000,
    folder: FOLDER,
    nvidia: true,
    error: null,
  },
};

function initialState(scenario: PreviewSubtitleAiScenario): SubtitleAiState {
  const absent = missing(READY);
  const withRun = (run: Partial<SubtitleAiRun>): SubtitleAiState => ({ ...READY, run: { ...RUN, ...run } });
  switch (scenario) {
    case "player-ai-checking": return { ...absent, parts: { ...absent.parts, status: "checking" } };
    case "player-ai-ready":
    case "player-ai-start-refused": return READY;
    case "player-ai-missing": return absent;
    case "player-ai-partly": return withPart(absent, "translate", true);
    case "player-ai-no-space": return { ...absent, parts: { ...absent.parts, freeBytes: 3_000_000_000 } };
    case "player-ai-downloading": return {
      ...absent, parts: { ...absent.parts, status: "downloading", doneBytes: 2_250_000_000, missingBytes: TOTAL_BYTES - 2_250_000_000 },
    };
    case "player-ai-download-failed": return { ...absent, parts: { ...absent.parts, status: "failed", error: "network" } };
    case "player-ai-running": return withRun({});
    case "player-ai-slow": return { ...withRun({ slow: true }), parts: { ...READY.parts, nvidia: false } };
    case "player-ai-waiting": return withRun({ status: "waiting" });
    case "player-ai-uploading": return withRun({ status: "uploading", percent: 97 });
    case "player-ai-done": return withRun({ status: "done", percent: 100, doneUntilMs: 4_344_000, fileName: "展览记录_1.zh.srt" });
    case "player-ai-stopped": return withRun({ status: "stopped" });
    case "player-ai-upload-failed": return withRun({ status: "failed", percent: 100, error: "upload" });
    case "player-ai-battery": return withRun({ status: "failed", percent: 0, doneUntilMs: 0, error: "battery" });
  }
}

function withPart(state: SubtitleAiState, id: "listen" | "translate", custom: boolean): SubtitleAiState {
  const items = state.parts.items.map((item) => (item.id === id ? { ...item, present: true, custom } : item));
  const missingBytes = items.reduce((sum, item) => sum + (item.present ? 0 : item.bytes), 0);
  return { ...state, parts: { ...state.parts, items, missingBytes, doneBytes: TOTAL_BYTES - missingBytes } };
}

/** The backend of the AI subtitles for the preview: every call answers with the state it would push. */
export function createSyntheticSubtitleAi(scenario: PreviewSubtitleAiScenario): {
  port: SubtitleAiPort;
  hasLines: () => boolean;
} {
  let state = initialState(scenario);
  let runs = 1;
  const listeners = new Set<(state: SubtitleAiState) => void>();
  const push = (next: SubtitleAiState) => {
    state = next;
    for (const listener of listeners) listener(state);
  };
  const setRun = (run: Partial<SubtitleAiRun>) => push({ ...state, run: { ...(state.run ?? RUN), ...run } });

  const begin = ({ sourceLang, targetLang }: SubtitleAiRequest, base: SubtitleAiState) => {
    push({
      ...base,
      target: targetLang,
      run: {
        ...RUN, runId: `preview-run-${++runs}`, status: "listening", sourceLang, targetLang, doneUntilMs: 0, percent: 0,
      },
    });
    setTimeout(() => setRun({ status: "translating", sourceLang: sourceLang ?? "ja", doneUntilMs: 258_000, percent: 2 }), 300);
  };

  const port: SubtitleAiPort = {
    subscribe(_input, onState) {
      listeners.add(onState);
      onState(state);
      return () => { listeners.delete(onState); };
    },
    async start(request) {
      if (scenario === "player-ai-start-refused") {
        await new Promise((resolve) => setTimeout(resolve, 400));
        throw { code: "ipc_failed" };
      }
      begin(request, state);
    },
    async stop() { setRun({ status: "stopped" }); },
    async retry() {
      setRun({ status: "uploading", error: null });
      setTimeout(() => setRun({ status: "done", fileName: "展览记录_1.zh.srt" }), 300);
    },
    async download({ thenStart }) {
      push({ ...state, parts: { ...state.parts, status: "downloading", error: null } });
      setTimeout(() => {
        if (state.parts.status !== "downloading") return;
        const ready = { ...state, parts: READY.parts };
        if (thenStart) begin(thenStart, ready);
        else push(ready);
      }, 1_500);
    },
    async cancelDownload() { push({ ...state, parts: { ...state.parts, status: "missing" } }); },
    async pickFile() {
      push(withPart(state, "translate", true));
      return { picked: true };
    },
    async pickFolder() {
      return { folderGrant: "preview-grant", folder: "E:\\AI", freeBytes: 500_000_000_000 };
    },
  };
  return { port, hasLines: () => (state.run?.doneUntilMs ?? 0) > 0 };
}
