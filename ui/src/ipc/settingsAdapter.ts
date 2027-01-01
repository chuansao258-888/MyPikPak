import type {
  PreferenceKey,
  ProxyPreference,
  SettingsApplyStatus,
  SettingsCategoryId,
  SettingsPort,
  SettingsSnapshot,
  SettingsValues,
  UpdateCheckResult,
  UserPreferenceValue,
  WallpaperPreference,
} from "../features/settings";
import { CLI_PREFERENCE_WIRE_KEY, toWirePreferenceKey } from "./cliPreferenceSeam";
import { callIpc, hasCapability, ipcError } from "./client";
import { commands } from "./commands";
import { subtitleAiStorageCommands } from "./subtitleAiSeam";
import { type CapabilitySnapshotDto, type LoginItemState, type NotificationPermission, type PreferenceKey as IpcPreferenceKey, type PreferenceValueDto_Serialize as IpcPreferenceValueDto, type PreferenceValueInputDto_Serialize as IpcPreferenceValueInputDto, type ProxyInputDto_Serialize as IpcProxyInputDto, type ProxyValueDto_Serialize as IpcProxyValueDto, type SettingsApplyStatus as IpcSettingsApplyStatus, type SettingsCategory as IpcSettingsCategory, type SettingsSnapshotDto_Serialize as IpcSettingsSnapshotDto, type UpdateCheckResult_Serialize as IpcUpdateCheckResult, type WallpaperSelection, type WallpaperSelectionDto } from "./generated/bindings";

export interface SettingsAdapterOptions {
  proxyAvailable?: boolean;
  updateAvailable?: boolean;
}

type RequiredKey = Exclude<PreferenceKey, "cliEnabled">;

const REQUIRED_KEYS: readonly RequiredKey[] = [
  "desktop.launch_at_login",
  "general.prevent_sleep",
  "general.clipboard_magnet",
  "desktop.magnet_protocol",
  "general.clipboard_share",
  "general.link_preview",
  "desktop.gpu_acceleration",
  "desktop.compat_rendering",
  "appearance.wallpaper",
  "appearance.blur",
  "appearance.brightness",
  "appearance.transparency",
  "appearance.sidebar_blur",
  "transfer.max_concurrent",
  "transfer.max_concurrent_uploads",
  "transfer.global_rate_limit_kib",
  "download.default_directory",
  "transfer.ask_before_download",
  "notifications.task_completed",
  "notifications.task_failed",
  "network.proxy",
];

function mapCategory(cat: IpcSettingsCategory): SettingsCategoryId | null {
  switch (cat) {
    case "basic":
    case "appearance":
    case "transfer":
    case "download":
    case "notifications":
    case "proxy":
    case "about":
      return cat;
    case "playback":
      return null;
    default:
      return null;
  }
}

function mapNotificationPermission(raw: NotificationPermission): "granted" | "denied" | "unknown" {
  if (raw === "granted" || raw === "denied" || raw === "unknown") return raw;
  return "unknown";
}

export function normalizeLoginItemState(raw: LoginItemState): "enabled" | "disabled" | "unknown" {
  if (raw === "enabled" || raw === "disabled" || raw === "unknown") return raw;
  return "unknown";
}

function mapWallpaperFromDto(raw: WallpaperSelectionDto): WallpaperPreference {
  if (raw.kind === "custom") {
    return {
      kind: "custom",
      token: raw.token,
      displayName: raw.display_name,
      previewUrl: raw.previewUrl,
    };
  }
  if (raw.kind === "builtin") {
    return { kind: "builtin", id: raw.id };
  }
  return { kind: "default" };
}

function mapProxyFromDto(
  raw: IpcProxyValueDto,
  hasPassword: boolean,
  activeLabel: string,
): ProxyPreference {
  if (raw.mode === "custom" && raw.custom) {
    const mode = raw.custom.protocol === "socks5" ? "socks5" : "http";
    return {
      mode,
      host: raw.custom.host,
      port: raw.custom.port,
      username: raw.custom.username ?? undefined,
      hasPassword,
      activeLabel,
    };
  }
  if (raw.mode === "none") {
    return { mode: "none", hasPassword, activeLabel };
  }
  return { mode: "system", hasPassword, activeLabel };
}

export function mapProxyToInputDto(proxy: ProxyPreference): IpcProxyInputDto {
  const isCustom = proxy.mode === "http" || proxy.mode === "socks5";
  return {
    mode: isCustom ? "custom" : proxy.mode === "none" ? "none" : "system",
    custom: isCustom
      ? {
          protocol: proxy.mode === "socks5" ? "socks5" : "http",
          host: proxy.host ?? "",
          port: proxy.port ?? 0,
          username: proxy.username ?? null,
        }
      : null,
    password: proxy.password ? proxy.password : null,
    clearPassword: Boolean(proxy.clearPassword),
  };
}

export function mapPreferenceValueToInput(value: UserPreferenceValue): IpcPreferenceValueInputDto {
  switch (value.kind) {
    case "bool":
      return { kind: "bool", value: value.value };
    case "int":
      return { kind: "int", value: value.value };
    case "wallpaper": {
      const sel: WallpaperSelection =
        value.value.kind === "custom"
          ? { kind: "custom", token: value.value.token, display_name: value.value.displayName }
          : value.value.kind === "builtin"
            ? { kind: "builtin", id: value.value.id }
            : { kind: "default" };
      return { kind: "wallpaper", value: sel };
    }
    case "directory":
      return {
        kind: "directory",
        value: { grantId: value.value.grant || null, label: value.value.label },
      };
    case "proxy":
      return { kind: "proxy", value: mapProxyToInputDto(value.value) };
  }
}

export function mapApplyStatus(raw: IpcSettingsApplyStatus): SettingsApplyStatus {
  switch (raw.status) {
    case "applied":
      return { status: "applied" };
    case "saved_requires_restart":
      return { status: "saved_requires_restart" };
    case "os_denied":
      return { status: "os_denied" };
    case "storage_failed":
      return { status: "storage_failed" };
    case "runtime_apply_failed":
      return { status: "runtime_apply_failed" };
    case "proxy_test_failed":
      return { status: "proxy_test_failed", activeLabel: raw.activeLabel, code: raw.code };
    default:
      return { status: "storage_failed" };
  }
}

export function mapUpdateResult(raw: IpcUpdateCheckResult, currentVersion: string): UpdateCheckResult {
  switch (raw.status) {
    case "up_to_date":
      return { status: "up_to_date", currentVersion };
    case "available":
      return {
        status: "update_available",
        currentVersion,
        latestVersion: raw.version,
        releaseNotes: raw.notes ?? undefined,
      };
    case "unavailable":
      return { status: "unavailable" };
    default:
      return { status: "unavailable" };
  }
}

const HIDDEN_PREFERENCE_KEYS: readonly IpcPreferenceKey[] = [
  "history.view_mode",
  "history.filter",
  "player.volume",
];

export function mapSnapshotDto(dto: IpcSettingsSnapshotDto): SettingsSnapshot {
  const byKey = new Map<IpcPreferenceKey, IpcPreferenceValueDto>();
  for (const entry of dto.entries) {
    if ((HIDDEN_PREFERENCE_KEYS as readonly string[]).includes(entry.key)) {
      continue;
    }
    byKey.set(entry.key, entry.value);
  }
  for (const req of REQUIRED_KEYS) {
    if (!byKey.has(req)) {
      throw ipcError("invalid_settings_snapshot", "errors.unknown", "manual");
    }
  }

  const readBool = (key: RequiredKey): boolean => {
    const v = byKey.get(key);
    if (v?.kind !== "bool") throw ipcError("invalid_settings_snapshot", "errors.unknown", "manual");
    return v.value;
  };
  const readInt = (key: RequiredKey): number => {
    const v = byKey.get(key);
    if (v?.kind !== "int") throw ipcError("invalid_settings_snapshot", "errors.unknown", "manual");
    return v.value;
  };

  const wp = byKey.get("appearance.wallpaper");
  const dir = byKey.get("download.default_directory");
  const proxy = byKey.get("network.proxy");
  if (wp?.kind !== "wallpaper" || dir?.kind !== "directory" || proxy?.kind !== "proxy") {
    throw ipcError("invalid_settings_snapshot", "errors.unknown", "manual");
  }

  const loginItem = normalizeLoginItemState(dto.summary.loginItemState);
  const launchAtLogin =
    loginItem === "enabled"
      ? true
      : loginItem === "disabled"
        ? false
        : readBool("desktop.launch_at_login");
  // MAG-1e: the stored intent loses to what HKCU actually says (another client
  // may have taken or dropped the handler).
  const magnetProtocol = normalizeLoginItemState(dto.summary.magnetProtocolState);
  const magnetProtocolEnabled =
    magnetProtocol === "enabled"
      ? true
      : magnetProtocol === "disabled"
        ? false
        : readBool("desktop.magnet_protocol");

  const values: SettingsValues = {
    "desktop.launch_at_login": launchAtLogin,
    "general.prevent_sleep": readBool("general.prevent_sleep"),
    "general.clipboard_magnet": readBool("general.clipboard_magnet"),
    "desktop.magnet_protocol": magnetProtocolEnabled,
    "general.clipboard_share": readBool("general.clipboard_share"),
    "general.link_preview": readBool("general.link_preview"),
    "desktop.gpu_acceleration": readBool("desktop.gpu_acceleration"),
    "desktop.compat_rendering": readBool("desktop.compat_rendering"),
    "appearance.wallpaper": mapWallpaperFromDto(wp.value),
    "appearance.blur": readInt("appearance.blur"),
    "appearance.brightness": readInt("appearance.brightness"),
    "appearance.transparency": readInt("appearance.transparency"),
    "appearance.sidebar_blur": readInt("appearance.sidebar_blur"),
    "transfer.max_concurrent": readInt("transfer.max_concurrent"),
    "transfer.max_concurrent_uploads": readInt("transfer.max_concurrent_uploads"),
    "transfer.global_rate_limit_kib": readInt("transfer.global_rate_limit_kib"),
    "download.default_directory": { grant: dir.value.grantId ?? "", label: dir.value.label },
    "transfer.ask_before_download": readBool("transfer.ask_before_download"),
    "notifications.task_completed": readBool("notifications.task_completed"),
    "notifications.task_failed": readBool("notifications.task_failed"),
    "network.proxy": mapProxyFromDto(proxy.value, dto.summary.proxyHasPassword, dto.summary.activeProxyLabel),
  };

  const cli = byKey.get(CLI_PREFERENCE_WIRE_KEY);
  if (cli?.kind === "bool") values.cliEnabled = cli.value;

  const categories: SettingsCategoryId[] = [];
  for (const cat of dto.categories) {
    const mapped = mapCategory(cat);
    if (mapped && !categories.includes(mapped)) categories.push(mapped);
  }

  return {
    categories,
    recoveredKeys: dto.recoveredKeys.flatMap((k): PreferenceKey[] => {
      if (k === CLI_PREFERENCE_WIRE_KEY) return ["cliEnabled"];
      return (REQUIRED_KEYS as readonly string[]).includes(k) ? [k as PreferenceKey] : [];
    }),
    summary: {
      values,
      appVersion: dto.summary.version,
      buildChannel: dto.summary.buildChannel,
      notificationPermission: mapNotificationPermission(dto.summary.notificationPermission),
      cacheBytes: dto.summary.searchCacheBytes,
      proxyAvailable: dto.summary.proxyAvailable,
      updateAvailable: dto.summary.updateAvailable,
    },
  };
}

export function createSettingsAdapter(
  capabilities: CapabilitySnapshotDto,
  options?: SettingsAdapterOptions,
): { settingsPort: SettingsPort } {
  const hasCap = (id: string) => hasCapability(capabilities, id);
  const capKnown = (id: string) =>
    capabilities.operations.some((op) => op.operationId === id);

  let currentVersion = "0.0.0";
  const allowProxy =
    options?.proxyAvailable !== false && (!capKnown("settings_test_proxy") || hasCap("settings_test_proxy"));
  const allowUpdate =
    options?.updateAvailable !== false && (!capKnown("desktop.update.check") || hasCap("desktop.update.check"));

  const settingsPort: SettingsPort = {
    async get({ expectedSessionId }) {
      const dto = await callIpc("settings_get", () => commands.settingsGet({ expectedSessionId }));
      const mapped = mapSnapshotDto(dto);
      currentVersion = mapped.summary.appVersion;
      return mapped;
    },

    async update({ expectedSessionId, key, value }) {
      const status = await callIpc("settings_update", () =>
        commands.settingsUpdate({
          expectedSessionId,
          key: toWirePreferenceKey(key),
          value: mapPreferenceValueToInput(value),
        }));
      return mapApplyStatus(status);
    },

    async pickWallpaper({ expectedSessionId }) {
      const res = await callIpc("settings_pick_wallpaper", () => commands.settingsPickWallpaper({ expectedSessionId }));
      if (res.cancelled || !res.token || !res.displayName || !res.previewUrl) {
        return { cancelled: true };
      }
      return {
        cancelled: false,
        token: res.token,
        displayName: res.displayName,
        previewUrl: res.previewUrl,
      };
    },

    async wallpaperFromEntry({ expectedSessionId, entryId }) {
      const res = await callIpc("settings_wallpaper_from_entry", () =>
        commands.settingsWallpaperFromEntry({ expectedSessionId, entryId }));
      if (res.cancelled || !res.token || !res.displayName || !res.previewUrl) {
        return { cancelled: true };
      }
      return {
        cancelled: false,
        token: res.token,
        displayName: res.displayName,
        previewUrl: res.previewUrl,
      };
    },

    async pickDirectory({ expectedSessionId }) {
      const res = await callIpc("transfer_pick_directory", () => commands.transferPickDirectory({ expectedSessionId, pick: true }));
      if (res.cancelled || !res.destination) {
        return { cancelled: true };
      }
      return {
        cancelled: false,
        grant: res.destination.destinationGrant,
        label: res.destination.destinationLabel,
      };
    },

    async clearCache({ expectedSessionId }) {
      return callIpc("settings_clear_cache", () => commands.settingsClearCache({ expectedSessionId }));
    },

    async getDiagnosticsStatus() {
      return callIpc("diagnostics_get_status", () => commands.diagnosticsGetStatus());
    },

    async setDebugLogging(enabled) {
      return callIpc("diagnostics_set_debug_logging", () => commands.diagnosticsSetDebugLogging({ enabled }));
    },

    async openLogsDir() {
      await callIpc("diagnostics_open_logs_dir", () => commands.diagnosticsOpenLogsDir());
    },

    async exportDiagnosticsBundle() {
      return callIpc("diagnostics_export_bundle", () => commands.diagnosticsExportBundle());
    },
  };

  const subtitleAi = subtitleAiStorageCommands();
  if (subtitleAi) {
    settingsPort.getSubtitleAiStorage = ({ expectedSessionId }) => subtitleAi.read(expectedSessionId);
    settingsPort.deleteSubtitleAiParts = ({ expectedSessionId }) => subtitleAi.remove(expectedSessionId);
  }

  if (allowProxy) {
    settingsPort.testProxy = async ({ expectedSessionId, proxy }) => {
      const res = await callIpc("settings_test_proxy", () =>
        commands.settingsTestProxy({
          expectedSessionId,
          proxy: mapProxyToInputDto(proxy),
        }));
      if (res.ok) {
        return { ok: true, label: res.label ?? "" };
      }
      return {
        ok: false,
        activeConfigLabel: res.activeConfigLabel ?? "",
        code: res.code ?? "proxy_test_failed",
      };
    };
  }

  if (allowUpdate) {
    settingsPort.checkUpdate = async ({ expectedSessionId }) => {
      const res = await callIpc("desktop_check_update", () => commands.desktopCheckUpdate({ expectedSessionId }));
      return mapUpdateResult(res, currentVersion);
    };
  }

  return { settingsPort };
}
