import { zhCN } from "../../../locales/zh-CN";
import { formatFixed } from "../../../domain/format";
import type {
  PreferenceKey,
  ProxyPreference,
  SettingsApplyStatus,
  SettingsCategoryId,
  SettingsPort,
  SettingsSnapshot,
  SettingsValues,
  UserPreferenceValue,
  WallpaperPreference,
} from "./types";

export interface KeyFeedback {
  kind: "saved" | "error" | "os_denied" | "requires_restart" | "runtime_failed" | "proxy_test_failed";
  message: string;
}

export interface LiveAppearance {
  wallpaper: WallpaperPreference;
  blur: number;
  brightness: number;
  transparency: number;
  sidebarBlur: number;
}

/**
 * Map `appearance.transparency` (0..100, default 50) to `--glass-alpha-scale`:
 * 0 -> 1.6x, 50 -> 1.0x, 100 -> 0.35x.
 */
export function transparencyToGlassAlphaScale(value: number): number {
  const clamped = Math.max(0, Math.min(100, Number.isFinite(value) ? value : 50));
  if (clamped <= 50) {
    return Number(formatFixed(1.6 - (clamped / 50) * 0.6, 4));
  }
  return Number(formatFixed(1.0 - ((clamped - 50) / 50) * 0.65, 4));
}

export function toPreferenceValue(key: PreferenceKey, raw: SettingsValues[PreferenceKey]): UserPreferenceValue {
  if (
    key === "appearance.blur" ||
    key === "appearance.brightness" ||
    key === "appearance.transparency" ||
    key === "appearance.sidebar_blur" ||
    key === "transfer.max_concurrent" ||
    key === "transfer.max_concurrent_uploads" ||
    key === "transfer.global_rate_limit_kib"
  ) {
    return { kind: "int", value: raw as number };
  }
  if (key === "appearance.wallpaper") {
    return { kind: "wallpaper", value: raw as WallpaperPreference };
  }
  if (key === "download.default_directory") {
    return { kind: "directory", value: raw as SettingsValues["download.default_directory"] };
  }
  if (key === "network.proxy") {
    return { kind: "proxy", value: raw as SettingsValues["network.proxy"] };
  }
  return { kind: "bool", value: raw as boolean };
}

export function fromPreferenceValue<K extends PreferenceKey>(value: UserPreferenceValue): SettingsValues[K] {
  return value.value as SettingsValues[K];
}

export function sanitizeValueForState<K extends PreferenceKey>(
  key: K,
  raw: SettingsValues[K],
): SettingsValues[K] {
  if (key !== "network.proxy") return raw;
  const copy = { ...(raw as ProxyPreference) };
  delete copy.password;
  delete copy.clearPassword;
  return copy as SettingsValues[K];
}

export function filterCategories(
  raw: SettingsCategoryId[],
  port: SettingsPort,
  snapshot: SettingsSnapshot | null,
): SettingsCategoryId[] {
  const proxyAllowed = Boolean(port.testProxy) && snapshot?.summary.proxyAvailable !== false;
  const allowed: SettingsCategoryId[] = [
    "basic",
    "appearance",
    "transfer",
    "download",
    "notifications",
    ...(proxyAllowed ? (["proxy"] as const) : []),
    "about",
  ];
  return allowed.filter((cat) => raw.includes(cat));
}

export function resolveFailureFeedback(result: SettingsApplyStatus): KeyFeedback {
  if (result.status === "os_denied") {
    return { kind: "os_denied", message: zhCN.settings.osDenied };
  }
  if (result.status === "runtime_apply_failed") {
    return { kind: "runtime_failed", message: zhCN.settings.runtimeFailed };
  }
  if (result.status === "proxy_test_failed") {
    return {
      kind: "proxy_test_failed",
      message: zhCN.settings.proxy.testFailed(result.code ?? "proxy_test_failed", result.activeLabel),
    };
  }
  return { kind: "error", message: zhCN.settings.saveFailed };
}

/**
 * M7B-U-15: Merge freshly loaded server values with any keys currently being saved,
 * so an in-flight optimistic edit is never clobbered by a reopen refresh.
 */
export function mergeLoadedValues(
  loaded: SettingsValues,
  currentValues: SettingsValues | null,
  currentCommitted: SettingsValues | null,
  savingKeys: Partial<Record<PreferenceKey, boolean>>,
): { nextValues: SettingsValues; nextCommitted: SettingsValues } {
  const nextValues: SettingsValues = { ...loaded };
  const nextCommitted: SettingsValues = { ...loaded };
  for (const key of Object.keys(savingKeys) as PreferenceKey[]) {
    if (!savingKeys[key]) continue;
    if (currentValues) {
      (nextValues as Record<PreferenceKey, SettingsValues[PreferenceKey]>)[key] = currentValues[key];
    }
    if (currentCommitted) {
      (nextCommitted as Record<PreferenceKey, SettingsValues[PreferenceKey]>)[key] = currentCommitted[key];
    }
  }
  return { nextValues, nextCommitted };
}

export function applyCommittedUpdate<K extends PreferenceKey>(
  key: K,
  seq: number,
  finalValue: SettingsValues[K],
  committedSeq: Partial<Record<PreferenceKey, number>>,
  committedValues: SettingsValues,
): SettingsValues {
  if (seq > (committedSeq[key] ?? 0)) {
    committedSeq[key] = seq;
    return { ...committedValues, [key]: finalValue };
  }
  return committedValues;
}
