import type {
  PreferenceKey,
  SettingsPort,
  SettingsSnapshot,
  SettingsValues,
} from "../../src/features/settings";

export type PreviewSettingsMode =
  | "default"
  | "write-fail"
  | "os-denied"
  | "restart-required"
  | "proxy-fail"
  | "wallpaper-cancel"
  | "wallpaper-invalid"
  | "recovered";

const SAMPLE_WALLPAPER_URL =
  "data:image/svg+xml;utf8," +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#6ca6cd"/><stop offset="100%" stop-color="#c6e2ff"/></linearGradient></defs><rect width="320" height="180" fill="url(#g)"/></svg>',
  );

function createDefaultValues(): SettingsValues {
  return {
    "desktop.launch_at_login": false,
    "general.prevent_sleep": true,
    "general.clipboard_magnet": true,
    "desktop.magnet_protocol": false,
    "general.clipboard_share": true,
    "general.link_preview": true,
    "desktop.gpu_acceleration": true,
    "desktop.compat_rendering": false,
    "appearance.wallpaper": { kind: "default" },
    "appearance.blur": 0,
    "appearance.brightness": 100,
    "appearance.transparency": 50,
    "appearance.sidebar_blur": 28,
    "transfer.max_concurrent": 5,
    "transfer.max_concurrent_uploads": 5,
    "transfer.global_rate_limit_kib": 0,
    "download.default_directory": {
      grant: "grant-default-downloads",
      label: "下载",
    },
    "transfer.ask_before_download": true,
    "notifications.task_completed": true,
    "notifications.task_failed": true,
    "network.proxy": {
      mode: "system",
      activeLabel: "系统代理",
    },
  };
}

export interface PreviewSettingsExtras {
  /** CLI-R2: a backend without the switch. */
  cliPreference?: "absent";
  /** SAI-R13: installed by default; "none" = nothing installed, "absent" = a backend without the commands. */
  saiParts?: "busy" | "none" | "absent";
  saiDeleteFail?: boolean;
}

export function createSyntheticSettingsPort(
  mode: PreviewSettingsMode = "default",
  extras: PreviewSettingsExtras = {},
): SettingsPort {
  let values = createDefaultValues();
  if (extras.cliPreference !== "absent") values.cliEnabled = false;
  let installedBytes = extras.saiParts === "none" ? 0 : 7.5 * 1024 ** 3;
  let cacheBytes = 12 * 1024 * 1024;
  let debugEnabled = false;

  const port: SettingsPort = {
    async get(): Promise<SettingsSnapshot> {
      return {
        categories: ["basic", "appearance", "transfer", "download", "notifications", "proxy", "about"],
        recoveredKeys: mode === "recovered" ? ["appearance.blur"] : [],
        summary: {
          values: { ...values },
          appVersion: "0.7.0",
          buildChannel: "preview",
          notificationPermission: mode === "os-denied" ? "denied" : "granted",
          cacheBytes,
        },
      };
    },
    async update({ key, value }) {
      if (mode === "write-fail") {
        return { status: "storage_failed" };
      }
      if (mode === "os-denied") {
        return { status: "os_denied" };
      }
      if (
        mode === "restart-required" ||
        key === "desktop.gpu_acceleration" ||
        key === "desktop.compat_rendering"
      ) {
        values = { ...values, [key]: value.value as SettingsValues[PreferenceKey] };
        return { status: "saved_requires_restart", value };
      }
      if (key === "network.proxy" && value.kind === "proxy") {
        const sanitized = { ...value.value };
        delete sanitized.password;
        values = { ...values, [key]: sanitized };
        return { status: "applied", value: { kind: "proxy", value: sanitized } };
      }
      values = { ...values, [key]: value.value as SettingsValues[PreferenceKey] };
      return { status: "applied", value };
    },
    async pickWallpaper() {
      if (mode === "wallpaper-cancel") {
        return { cancelled: true };
      }
      if (mode === "wallpaper-invalid") {
        throw { code: "wallpaper_unsupported" };
      }
      return {
        cancelled: false,
        token: "custom-preview-wallpaper-1",
        displayName: "晴空渐变",
        previewUrl: SAMPLE_WALLPAPER_URL,
      };
    },
    async wallpaperFromEntry({ entryId }) {
      return {
        cancelled: false,
        token: `entry-preview-wallpaper-${entryId}`,
        displayName: "晴空渐变",
        previewUrl: SAMPLE_WALLPAPER_URL,
      };
    },
    async pickDirectory() {
      return {
        cancelled: false,
        grant: "grant-custom-downloads",
        label: "下载 / MyPikPak",
      };
    },
    async testProxy({ proxy }) {
      if (mode === "proxy-fail") {
        return {
          ok: false,
          activeConfigLabel: values["network.proxy"].activeLabel ?? "系统代理",
          code: "proxy_unreachable",
        };
      }
      const label =
        proxy.mode === "system"
          ? "系统代理"
          : proxy.mode === "none"
            ? "直连"
            : `${proxy.mode.toUpperCase()} ${proxy.host ?? ""}:${proxy.port ?? ""}`;
      return { ok: true, label };
    },
    async clearCache() {
      const cleared = cacheBytes;
      cacheBytes = 0;
      return { cleared: true, cacheBytes: cleared };
    },
    async checkUpdate() {
      return { status: "up_to_date", currentVersion: "0.7.0" };
    },
    async getDiagnosticsStatus() {
      return { debugEnabled, logDirLabel: "%APPDATA%\\com.mypikpak.client.v2\\logs" };
    },
    async setDebugLogging(enabled) {
      debugEnabled = enabled;
      return { debugEnabled, logDirLabel: "%APPDATA%\\com.mypikpak.client.v2\\logs" };
    },
    async openLogsDir() {},
  };
  if (extras.saiParts !== "absent") {
    port.getSubtitleAiStorage = async () => ({
      installedBytes,
      folder: "D:\\MyPikPak\\models",
      busy: extras.saiParts === "busy",
    });
    port.deleteSubtitleAiParts = async () => {
      if (extras.saiDeleteFail) throw { code: "storage_failed", retry: "manual" };
      installedBytes = 0;
    };
  }
  return port;
}
