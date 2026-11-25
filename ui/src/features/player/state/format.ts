import { zhCN } from "../../../locales/zh-CN";
import type { PlaybackRate, VariantLabel } from "./types";

export const PLAYBACK_RATES_DESC: readonly PlaybackRate[] = [
  "R3_0",
  "R2_0",
  "R1_5",
  "R1_25",
  "R1_0",
  "R0_5",
];

function pad2(n: number): string {
  return String(Math.floor(n)).padStart(2, "0");
}

/**
 * M8-R68: When total duration >= 1 hour (3,600,000 ms), format both position and
 * duration as H:MM:SS; otherwise format as M:SS.
 */
export function formatPlayerTime(ms: number, durationMs: number): string {
  const safeMs = Number.isFinite(ms) && ms > 0 ? ms : 0;
  const safeDur = Number.isFinite(durationMs) && durationMs > 0 ? durationMs : 0;
  const totalSeconds = Math.floor(safeMs / 1000);
  const useHours = safeDur >= 3_600_000;

  if (useHours) {
    const hours = Math.floor(totalSeconds / 3600);
    const minutes = Math.floor((totalSeconds % 3600) / 60);
    const seconds = totalSeconds % 60;
    return `${hours}:${pad2(minutes)}:${pad2(seconds)}`;
  }

  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${minutes}:${pad2(seconds)}`;
}

export function getRateLabel(rate: PlaybackRate | null): string {
  return rate ? zhCN.player.rateLabels[rate] : "—";
}

export function getVariantLabel(label: VariantLabel): string {
  return zhCN.player.variantLabels[label];
}
