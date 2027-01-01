export type SettingsCategoryId =
  | "basic"
  | "appearance"
  | "transfer"
  | "download"
  | "notifications"
  | "proxy"
  | "about";

export type PreferenceKey =
  | "desktop.launch_at_login"
  | "general.prevent_sleep"
  | "general.clipboard_magnet"
  | "desktop.magnet_protocol"
  | "general.clipboard_share"
  | "general.link_preview"
  | "desktop.gpu_acceleration"
  | "desktop.compat_rendering"
  | "appearance.wallpaper"
  | "appearance.blur"
  | "appearance.brightness"
  | "appearance.transparency"
  | "appearance.sidebar_blur"
  | "transfer.max_concurrent"
  | "transfer.max_concurrent_uploads"
  | "transfer.global_rate_limit_kib"
  | "download.default_directory"
  | "transfer.ask_before_download"
  | "notifications.task_completed"
  | "notifications.task_failed"
  | "network.proxy"
  | "cliEnabled";

export type WallpaperPreference =
  | { kind: "default" }
  | { kind: "builtin"; id: string }
  | { kind: "custom"; token: string; displayName: string; previewUrl?: string };

export type ProxyMode = "system" | "none" | "http" | "socks5";

export interface ProxyPreference {
  mode: ProxyMode;
  host?: string;
  port?: number;
  username?: string;
  hasPassword?: boolean;
  /** Transient password only during test/submit; never retained in React state after submit. */
  password?: string;
  /** Explicit flag to clear a stored proxy password. */
  clearPassword?: boolean;
  activeLabel?: string;
}

export interface DirectoryPreference {
  grant: string;
  label: string;
}

export type UserPreferenceValue =
  | { kind: "bool"; value: boolean }
  | { kind: "int"; value: number }
  | { kind: "wallpaper"; value: WallpaperPreference }
  | { kind: "directory"; value: DirectoryPreference }
  | { kind: "proxy"; value: ProxyPreference };

export interface SettingsValues {
  "desktop.launch_at_login": boolean;
  "general.prevent_sleep": boolean;
  "general.clipboard_magnet": boolean;
  "desktop.magnet_protocol": boolean;
  "general.clipboard_share": boolean;
  "general.link_preview": boolean;
  "desktop.gpu_acceleration": boolean;
  "desktop.compat_rendering": boolean;
  "appearance.wallpaper": WallpaperPreference;
  "appearance.blur": number;
  "appearance.brightness": number;
  "appearance.transparency": number;
  "appearance.sidebar_blur": number;
  "transfer.max_concurrent": number;
  "transfer.max_concurrent_uploads": number;
  "transfer.global_rate_limit_kib": number;
  "download.default_directory": DirectoryPreference;
  "transfer.ask_before_download": boolean;
  "notifications.task_completed": boolean;
  "notifications.task_failed": boolean;
  "network.proxy": ProxyPreference;
  /** CLI-R2: absent while the backend does not offer the switch. */
  cliEnabled?: boolean;
}

export interface SettingsSummary {
  values: SettingsValues;
  appVersion: string;
  buildChannel: string;
  notificationPermission: "granted" | "denied" | "unknown";
  cacheBytes: number | null;
  proxyAvailable?: boolean;
  updateAvailable?: boolean;
}

export interface SettingsSnapshot {
  categories: SettingsCategoryId[];
  summary: SettingsSummary;
  recoveredKeys: PreferenceKey[];
}

export type SettingsApplyStatus =
  | { status: "applied"; value?: UserPreferenceValue }
  | { status: "saved_requires_restart"; value?: UserPreferenceValue }
  | { status: "os_denied"; reason?: string }
  | { status: "storage_failed"; messageKey?: string }
  | { status: "runtime_apply_failed"; messageKey?: string }
  | { status: "proxy_test_failed"; activeLabel: string; code?: string };

export type PickWallpaperResult =
  | { cancelled: true }
  | { cancelled: false; token: string; displayName: string; previewUrl: string };

export type PickDirectoryResult =
  | { cancelled: true }
  | { cancelled: false; grant: string; label: string };

export type ProxyTestResult =
  | { ok: true; label: string }
  | { ok: false; activeConfigLabel: string; code: string };

export interface ClearCacheResult {
  cleared: boolean;
  cacheBytes: number;
}

export type UpdateCheckResult =
  | { status: "up_to_date"; currentVersion: string }
  | { status: "update_available"; currentVersion: string; latestVersion: string; releaseNotes?: string }
  | { status: "unavailable" }
  | { status: "error"; code: string; retry: "manual" };

export interface DiagnosticsStatus {
  debugEnabled: boolean;
  logDirLabel: string;
}

export interface DiagnosticsExportResult {
  folderLabel: string;
}

export interface SubtitleAiStorage {
  installedBytes: number;
  folder: string;
  /** A run is using the models. */
  busy: boolean;
}

export interface SettingsPort {
  get(input: { expectedSessionId: string }): Promise<SettingsSnapshot>;
  update(input: {
    expectedSessionId: string;
    key: PreferenceKey;
    value: UserPreferenceValue;
  }): Promise<SettingsApplyStatus>;
  pickWallpaper?(input: { expectedSessionId: string }): Promise<PickWallpaperResult>;
  wallpaperFromEntry?(input: { expectedSessionId: string; entryId: string }): Promise<PickWallpaperResult>;
  pickDirectory?(input: { expectedSessionId: string }): Promise<PickDirectoryResult>;
  testProxy?(input: { expectedSessionId: string; proxy: ProxyPreference }): Promise<ProxyTestResult>;
  clearCache?(input: { expectedSessionId: string }): Promise<ClearCacheResult>;
  checkUpdate?(input: { expectedSessionId: string }): Promise<UpdateCheckResult>;
  /** SAI-R13: both are absent while the backend does not offer them. */
  getSubtitleAiStorage?(input: { expectedSessionId: string }): Promise<SubtitleAiStorage>;
  deleteSubtitleAiParts?(input: { expectedSessionId: string }): Promise<void>;
  getDiagnosticsStatus?(): Promise<DiagnosticsStatus>;
  setDebugLogging?(enabled: boolean): Promise<DiagnosticsStatus>;
  openLogsDir?(): Promise<void>;
  exportDiagnosticsBundle?(): Promise<DiagnosticsExportResult>;
}
