import { formatMediaDuration } from "../../../domain/format";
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

/**
 * M8-R68: When total duration >= 1 hour (3,600,000 ms), format both position and
 * duration as H:MM:SS; otherwise format as M:SS.
 */
export function formatPlayerTime(ms: number, durationMs: number): string {
  const safeDuration = Number.isFinite(durationMs) && durationMs > 0 ? durationMs : 0;
  return formatMediaDuration(ms, { hours: safeDuration >= 3_600_000 });
}

export function getRateLabel(rate: PlaybackRate | null): string {
  return rate ? zhCN.player.rateLabels[rate] : "—";
}

export function getVariantLabel(label: VariantLabel): string {
  return zhCN.player.variantLabels[label];
}
