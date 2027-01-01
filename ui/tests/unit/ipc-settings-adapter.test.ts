import { createElement, Fragment } from "react";
import fs from "node:fs";
import path from "node:path";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsModal, useSettings, type SettingsPort } from "../../src/features/settings";
import {
  createSettingsAdapter,
  mapApplyStatus,
  mapPreferenceValueToInput,
  mapSnapshotDto,
  mapUpdateResult,
  normalizeLoginItemState,
} from "../../src/ipc/settingsAdapter";
import type {
  CapabilitySnapshotDto,
  PreferenceKey,
  SettingsSnapshotDto_Serialize,
} from "../../src/ipc/generated/bindings";

const mockCommands = vi.hoisted(() => ({
  settingsGet: vi.fn(),
  settingsUpdate: vi.fn(),
  settingsPickWallpaper: vi.fn(),
  settingsTestProxy: vi.fn(),
  settingsClearCache: vi.fn(),
  desktopCheckUpdate: vi.fn(),
  transferPickDirectory: vi.fn(),
}));

vi.mock("../../src/ipc/generated/bindings", () => ({
  commands: mockCommands,
}));

const BASE_CAPS = {
  operations: [
    { operationId: "desktop.update.check", enabled: true, reason: null },
  ],
} as unknown as CapabilitySnapshotDto;

function makeSnapshotDto(overrides?: Partial<SettingsSnapshotDto_Serialize>): SettingsSnapshotDto_Serialize {
  return {
    categories: ["basic", "appearance", "transfer", "download", "notifications", "proxy", "playback", "about"],
    entries: [
      { key: "desktop.launch_at_login", value: { kind: "bool", value: true } },
      { key: "general.prevent_sleep", value: { kind: "bool", value: false } },
      { key: "general.clipboard_magnet", value: { kind: "bool", value: true } },
      { key: "desktop.magnet_protocol", value: { kind: "bool", value: false } },
      { key: "general.clipboard_share", value: { kind: "bool", value: true } },
      { key: "general.link_preview", value: { kind: "bool", value: true } },
      { key: "desktop.gpu_acceleration", value: { kind: "bool", value: true } },
      { key: "desktop.compat_rendering", value: { kind: "bool", value: false } },
      { key: "appearance.wallpaper", value: { kind: "wallpaper", value: { kind: "custom", token: "wp-1", display_name: "海风", previewUrl: "asset://wp-1" } } },
      { key: "appearance.blur", value: { kind: "int", value: 6 } },
      { key: "appearance.brightness", value: { kind: "int", value: 95 } },
      { key: "appearance.transparency", value: { kind: "int", value: 75 } },
      { key: "appearance.sidebar_blur", value: { kind: "int", value: 28 } },
      { key: "transfer.max_concurrent", value: { kind: "int", value: 3 } },
      { key: "transfer.max_concurrent_uploads", value: { kind: "int", value: 3 } },
      { key: "transfer.global_rate_limit_kib", value: { kind: "int", value: 2048 } },
      { key: "download.default_directory", value: { kind: "directory", value: { grantId: "grant-dl", label: "下载" } } },
      { key: "transfer.ask_before_download", value: { kind: "bool", value: false } },
      { key: "notifications.task_completed", value: { kind: "bool", value: true } },
      { key: "notifications.task_failed", value: { kind: "bool", value: false } },
      {
        key: "network.proxy",
        value: {
          kind: "proxy",
          value: { mode: "custom", custom: { protocol: "socks5", host: "127.0.0.1", port: 1080, username: "u1" } },
        },
      },
      { key: "cliEnabled", value: { kind: "bool", value: false } },
    ],
    summary: {
      version: "0.7.0",
      buildChannel: "dev",
      defaultDirectoryLabel: "下载",
      notificationPermission: "denied",
      loginItemState: "enabled",
      magnetProtocolState: "disabled",
      activeProxyLabel: "SOCKS5 127.0.0.1:1080",
      proxyAvailable: true,
      proxyHasPassword: true,
      searchCacheBytes: 4096,
      updateAvailable: true,
    },
    recoveredKeys: ["appearance.blur"],
    ...overrides,
  };
}

describe("settingsAdapter", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("maps every PreferenceKey both directions and handles wallpaper/proxy/directory/loginItem shapes", async () => {
    mockCommands.settingsGet.mockResolvedValue(makeSnapshotDto());
    const { settingsPort } = createSettingsAdapter(BASE_CAPS);
    const snap = await settingsPort.get({ expectedSessionId: "s1" });

    expect(snap.categories).not.toContain("playback");
    expect(snap.summary.notificationPermission).toBe("denied");
    expect(snap.summary.cacheBytes).toBe(4096);
    expect(snap.summary.values["appearance.wallpaper"]).toEqual({
      kind: "custom",
      token: "wp-1",
      displayName: "海风",
      previewUrl: "asset://wp-1",
    });
    expect(snap.summary.values["download.default_directory"]).toEqual({ grant: "grant-dl", label: "下载" });
    expect(snap.summary.values["network.proxy"]).toEqual({
      mode: "socks5",
      host: "127.0.0.1",
      port: 1080,
      username: "u1",
      hasPassword: true,
      activeLabel: "SOCKS5 127.0.0.1:1080",
    });

    expect(normalizeLoginItemState("disabled")).toBe("disabled");
    expect(normalizeLoginItemState("unexpected" as never)).toBe("unknown");

    // Write mappings
    expect(mapPreferenceValueToInput({ kind: "bool", value: true })).toEqual({ kind: "bool", value: true });
    expect(mapPreferenceValueToInput({ kind: "int", value: 12 })).toEqual({ kind: "int", value: 12 });
    expect(mapPreferenceValueToInput({ kind: "directory", value: { grant: "g2", label: "D:\\dl" } })).toEqual({
      kind: "directory",
      value: { grantId: "g2", label: "D:\\dl" },
    });
    expect(mapPreferenceValueToInput({
      kind: "proxy",
      value: { mode: "http", host: "127.0.0.1", port: 8080, hasPassword: true },
    })).toEqual({
      kind: "proxy",
      value: { mode: "custom", custom: { protocol: "http", host: "127.0.0.1", port: 8080, username: null }, password: null, clearPassword: false },
    });
    expect(mapPreferenceValueToInput({
      kind: "proxy",
      value: { mode: "http", host: "127.0.0.1", port: 8080, clearPassword: true },
    })).toEqual({
      kind: "proxy",
      value: { mode: "custom", custom: { protocol: "http", host: "127.0.0.1", port: 8080, username: null }, password: null, clearPassword: true },
    });
  });

  it("throws typed error when any preference key is missing", () => {
    const dto = makeSnapshotDto();
    dto.entries = dto.entries.filter((e) => e.key !== "appearance.blur");
    expect(() => mapSnapshotDto(dto)).toThrowError();
  });

  it("gates testProxy and checkUpdate by capabilities and summary flags, and maps pickDirectory via transferPickDirectory", async () => {
    const disabledCaps = {
      operations: [{ operationId: "desktop.update.check", enabled: false, reason: null }],
    } as unknown as CapabilitySnapshotDto;
    const { settingsPort: portNoUpdate } = createSettingsAdapter(disabledCaps, { proxyAvailable: false });
    expect(portNoUpdate.checkUpdate).toBeUndefined();
    expect(portNoUpdate.testProxy).toBeUndefined();

    mockCommands.transferPickDirectory.mockResolvedValue({
      cancelled: false,
      destination: { destinationGrant: "g-new", destinationLabel: "NewDir" },
    });
    const dir = await portNoUpdate.pickDirectory?.({ expectedSessionId: "s1" });
    expect(dir).toEqual({ cancelled: false, grant: "g-new", label: "NewDir" });
  });

  it("maps every apply status, unknown status, update result, and propagates session_changed", async () => {
    expect(mapApplyStatus({ status: "applied" })).toEqual({ status: "applied" });
    expect(mapApplyStatus({ status: "saved_requires_restart" })).toEqual({ status: "saved_requires_restart" });
    expect(mapApplyStatus({ status: "os_denied" })).toEqual({ status: "os_denied" });
    expect(mapApplyStatus({ status: "storage_failed" })).toEqual({ status: "storage_failed" });
    expect(mapApplyStatus({ status: "runtime_apply_failed" })).toEqual({ status: "runtime_apply_failed" });
    expect(mapApplyStatus({ status: "proxy_test_failed", activeLabel: "系统代理", code: "proxy_timeout" })).toEqual({
      status: "proxy_test_failed",
      activeLabel: "系统代理",
      code: "proxy_timeout",
    });
    expect(mapApplyStatus({ status: "future_unknown" } as never)).toEqual({ status: "storage_failed" });

    expect(mapUpdateResult({ status: "available", version: "0.9.0", notes: "fix" }, "0.7.0")).toEqual({
      status: "update_available",
      currentVersion: "0.7.0",
      latestVersion: "0.9.0",
      releaseNotes: "fix",
    });

    mockCommands.settingsGet.mockRejectedValue({ code: "session_changed", messageKey: "auth.session_changed", retry: "none" });
    const { settingsPort } = createSettingsAdapter(BASE_CAPS);
    await expect(settingsPort.get({ expectedSessionId: "stale" })).rejects.toMatchObject({ code: "session_changed" });
  });

  it("contract test: handles every SettingsCategory, PreferenceKey, and SettingsApplyStatus in bindings.ts", () => {
    const bindingsText = fs.readFileSync(
      path.resolve(import.meta.dirname, "../../src/ipc/generated/bindings.ts"),
      "utf8",
    );
    const adapterText = fs.readFileSync(
      path.resolve(import.meta.dirname, "../../src/ipc/settingsAdapter.ts"),
      "utf8",
    );

    const catMatch = /export type SettingsCategory = ([^;]+);/.exec(bindingsText);
    const keyMatch = /export type PreferenceKey = ([^;]+);/.exec(bindingsText);
    const statusMatch = /export type SettingsApplyStatus = ([^;]+);/.exec(bindingsText);

    expect(catMatch).not.toBeNull();
    expect(keyMatch).not.toBeNull();
    expect(statusMatch).not.toBeNull();

    const cats = [...catMatch![1]!.matchAll(/"([^"]+)"/g)].map((m) => m[1]!);
    const keys = [...keyMatch![1]!.matchAll(/"([^"]+)"/g)].map((m) => m[1]!) as PreferenceKey[];
    const statuses = [...statusMatch![1]!.matchAll(/status: "([^"]+)"/g)].map((m) => m[1]!);

    for (const c of cats) expect(adapterText).toContain(`"${c}"`);
    for (const k of keys) expect(adapterText).toContain(`"${k}"`);
    for (const s of statuses) expect(adapterText).toContain(`"${s}"`);
  });

  it("M7B-I-02: never mutates port on get() and shows 代理 again when proxyAvailable becomes true", async () => {
    const first = makeSnapshotDto();
    first.summary.proxyAvailable = false;
    first.categories = first.categories.filter((c) => c !== "proxy");
    const second = makeSnapshotDto();
    second.summary.proxyAvailable = true;

    mockCommands.settingsGet.mockResolvedValueOnce(first).mockResolvedValueOnce(second);
    const { settingsPort } = createSettingsAdapter(BASE_CAPS);

    function Harness({ port }: { port: SettingsPort }) {
      const s = useSettings({ port, sessionId: "s1", open: true });
      return createElement(
        Fragment,
        null,
        createElement(
          "button",
          { type: "button", onClick: () => void s.reload() },
          "reload-btn",
        ),
        createElement(SettingsModal, { open: true, port, settings: s, onClose: () => {} }),
      );
    }

    render(createElement(Harness, { port: settingsPort }));
    await waitFor(() => expect(screen.getByRole("button", { name: "基本" })).toBeInTheDocument());
    expect(screen.queryByRole("button", { name: "代理" })).not.toBeInTheDocument();
    expect(settingsPort.testProxy).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "reload-btn" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "代理" })).toBeInTheDocument());
  });

  it("M7B-I-03: maps loginItemState enabled/disabled/unknown to desktop.launch_at_login", () => {
    const enabledDto = makeSnapshotDto();
    enabledDto.entries[0] = { key: "desktop.launch_at_login", value: { kind: "bool", value: false } };
    enabledDto.summary.loginItemState = "enabled";
    expect(mapSnapshotDto(enabledDto).summary.values["desktop.launch_at_login"]).toBe(true);

    const disabledDto = makeSnapshotDto();
    disabledDto.entries[0] = { key: "desktop.launch_at_login", value: { kind: "bool", value: true } };
    disabledDto.summary.loginItemState = "disabled";
    expect(mapSnapshotDto(disabledDto).summary.values["desktop.launch_at_login"]).toBe(false);

    const unknownDto = makeSnapshotDto();
    unknownDto.entries[0] = { key: "desktop.launch_at_login", value: { kind: "bool", value: true } };
    unknownDto.summary.loginItemState = "unknown";
    expect(mapSnapshotDto(unknownDto).summary.values["desktop.launch_at_login"]).toBe(true);
  });

  it("MAG-1E: maps magnetProtocolState over the stored desktop.magnet_protocol intent", () => {
    const entryIndex = (dto: SettingsSnapshotDto_Serialize) =>
      dto.entries.findIndex((entry) => entry.key === "desktop.magnet_protocol");

    const enabledDto = makeSnapshotDto();
    enabledDto.entries[entryIndex(enabledDto)] = { key: "desktop.magnet_protocol", value: { kind: "bool", value: false } };
    enabledDto.summary.magnetProtocolState = "enabled";
    expect(mapSnapshotDto(enabledDto).summary.values["desktop.magnet_protocol"]).toBe(true);

    const disabledDto = makeSnapshotDto();
    disabledDto.entries[entryIndex(disabledDto)] = { key: "desktop.magnet_protocol", value: { kind: "bool", value: true } };
    disabledDto.summary.magnetProtocolState = "disabled";
    expect(mapSnapshotDto(disabledDto).summary.values["desktop.magnet_protocol"]).toBe(false);

    // Unknown OS state falls back to the stored intent.
    const unknownDto = makeSnapshotDto();
    unknownDto.entries[entryIndex(unknownDto)] = { key: "desktop.magnet_protocol", value: { kind: "bool", value: true } };
    unknownDto.summary.magnetProtocolState = "unknown";
    expect(mapSnapshotDto(unknownDto).summary.values["desktop.magnet_protocol"]).toBe(true);
  });

  it("PERF-R5c: maps null searchCacheBytes to null cacheBytes", () => {
    const dto = makeSnapshotDto();
    dto.summary.searchCacheBytes = null;
    expect(mapSnapshotDto(dto).summary.cacheBytes).toBeNull();
  });
});
