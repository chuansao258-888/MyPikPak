import { act, render, renderHook, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { FeedbackProvider, FeedbackRegion } from "../../src/components";
import { usePreferences } from "../../src/app/hooks/usePreferences";
import { createSelectionActionGroups, type DriveEntry, type DrivePort } from "../../src/features/files";
import { useSettings, type PickWallpaperResult, type SettingsPort, type SettingsSnapshot, type SettingsValues } from "../../src/features/settings";
import { zhCN } from "../../src/locales/zh-CN";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeValues(wallpaper: SettingsValues["appearance.wallpaper"] = { kind: "default" }): SettingsValues {
  return {
    "desktop.launch_at_login": false,
    "general.prevent_sleep": true,
    "general.clipboard_magnet": true,
    "desktop.magnet_protocol": false,
    "general.clipboard_share": true,
    "general.link_preview": true,
    "desktop.gpu_acceleration": true,
    "desktop.compat_rendering": false,
    "appearance.wallpaper": wallpaper,
    "appearance.blur": 0,
    "appearance.brightness": 100,
    "appearance.transparency": 50,
    "appearance.sidebar_blur": 28,
    "transfer.max_concurrent": 5,
    "transfer.max_concurrent_uploads": 5,
    "transfer.global_rate_limit_kib": 0,
    "download.default_directory": { grant: "g1", label: "下载" },
    "transfer.ask_before_download": true,
    "notifications.task_completed": true,
    "notifications.task_failed": true,
    "network.proxy": { mode: "system", activeLabel: "系统代理" },
    cliEnabled: false,
  };
}

function makeSnapshot(wallpaper: SettingsValues["appearance.wallpaper"] = { kind: "default" }): SettingsSnapshot {
  return {
    categories: ["appearance"],
    recoveredKeys: [],
    summary: {
      values: makeValues(wallpaper),
      appVersion: "0.12.0",
      buildChannel: "test",
      notificationPermission: "granted",
      cacheBytes: 0,
    },
  };
}

function makeEntry(id: string, category: DriveEntry["category"], kind: DriveEntry["kind"] = category === "folder" ? "folder" : "file"): DriveEntry {
  return { id, name: `${id}.bin`, kind, category, sizeBytes: 1024, modifiedAt: null, starred: false };
}

function makeSelectionProps(entries: DriveEntry[], onSetWallpaper?: (entryId: string) => void) {
  return {
    open: true,
    drivePort: {} as DrivePort,
    selectedIds: entries.map((entry) => entry.id),
    selectedEntries: entries,
    items: entries,
    allSelectedStarred: false,
    hasMoveToTrash: false,
    hasCreateTarPack: false,
    onRunStar: vi.fn(),
    onRequestDetails: vi.fn(),
    onDownload: vi.fn(),
    onOpenTarDialog: vi.fn(),
    onOpenPicker: vi.fn(),
    onOpenRename: vi.fn(),
    onOpenTrashConfirm: vi.fn(),
    onSetWallpaper,
  };
}

function makeSettingsPort(overrides: Partial<SettingsPort> = {}): SettingsPort {
  return {
    get: vi.fn(async () => makeSnapshot()),
    update: vi.fn(async ({ value }) => ({ status: "applied" as const, value })),
    pickWallpaper: vi.fn(async () => ({
      cancelled: false as const,
      token: "picked-token",
      displayName: "Picked.jpg",
      previewUrl: "http://mypikpak-wallpaper.localhost/picked-token",
    })),
    wallpaperFromEntry: vi.fn(async ({ entryId }) => ({
      cancelled: false as const,
      token: `entry-${entryId}`,
      displayName: `${entryId}.jpg`,
      previewUrl: `http://mypikpak-wallpaper.localhost/entry-${entryId}`,
    })),
    ...overrides,
  };
}

function FeedbackHarness({ port, onReady }: {
  port: SettingsPort;
  onReady: (api: {
    setWallpaperFromEntry: (id: string) => Promise<void>;
    pickWallpaper: () => Promise<void>;
    wallpaperSrc: string;
    settingsOpen: boolean;
  }) => void;
}) {
  const prefs = usePreferences({
    sessionId: "s1",
    settingsPort: port,
    publishFeedback: vi.fn(),
  });
  onReady({
    setWallpaperFromEntry: prefs.setWallpaperFromEntry,
    pickWallpaper: prefs.settings.pickWallpaper,
    wallpaperSrc: prefs.wallpaperSrc,
    settingsOpen: prefs.settingsOpen,
  });
  return <FeedbackRegion id="app" />;
}

describe("LC-112 set drive image as wallpaper", () => {
  it("lc112_only_one_picture_has_the_entry", () => {
    const onSetWallpaper = vi.fn();
    const img1 = makeEntry("img-1", "image");
    const img2 = makeEntry("img-2", "image");
    const folder = makeEntry("dir-1", "folder");
    const video = makeEntry("vid-1", "video");

    const singleImageGroups = createSelectionActionGroups(makeSelectionProps([img1], onSetWallpaper));
    const group2 = singleImageGroups[1]!;
    const downloadIndex = group2.findIndex((action) => action.id === "download");
    const wallpaperIndex = group2.findIndex((action) => action.id === "wallpaper");
    expect(wallpaperIndex).toBe(downloadIndex + 1);
    expect(group2[wallpaperIndex]!.label).toBe(zhCN.files.setAsWallpaper);
    group2[wallpaperIndex]!.onSelect();
    expect(onSetWallpaper).toHaveBeenCalledWith("img-1");

    const twoImages = createSelectionActionGroups(makeSelectionProps([img1, img2], onSetWallpaper)).flat();
    expect(twoImages.some((action) => action.id === "wallpaper")).toBe(false);

    const folderActions = createSelectionActionGroups(makeSelectionProps([folder], onSetWallpaper)).flat();
    expect(folderActions.some((action) => action.id === "wallpaper")).toBe(false);

    const videoActions = createSelectionActionGroups(makeSelectionProps([video], onSetWallpaper)).flat();
    expect(videoActions.some((action) => action.id === "wallpaper")).toBe(false);

    const noCallback = createSelectionActionGroups(makeSelectionProps([img1], undefined)).flat();
    expect(noCallback.some((action) => action.id === "wallpaper")).toBe(false);
  });

  it("lc112_the_notice_stands_in_the_same_frame", async () => {
    const req = deferred<PickWallpaperResult>();
    const port = makeSettingsPort({
      wallpaperFromEntry: vi.fn(() => req.promise),
    });
    let api!: { setWallpaperFromEntry: (id: string) => Promise<void>; wallpaperSrc: string; settingsOpen: boolean };

    render(
      <FeedbackProvider dismissLabel="关闭">
        <FeedbackHarness port={port} onReady={(next) => { api = next; }} />
      </FeedbackProvider>,
    );
    await act(async () => {
      await Promise.resolve();
    });

    let pending!: Promise<void>;
    act(() => {
      pending = api.setWallpaperFromEntry("img-1");
    });

    expect(screen.getByText(zhCN.settings.appearance.wallpaperSettingNotice)).toBeTruthy();
    expect(document.querySelector(".mp-toast.mp-notice-card--info")?.textContent).toContain(zhCN.settings.appearance.wallpaperSettingNotice);

    await act(async () => {
      req.resolve({
        cancelled: false,
        token: "tok-1",
        displayName: "one.jpg",
        previewUrl: "http://mypikpak-wallpaper.localhost/tok-1",
      });
      await pending;
    });

    expect(screen.queryByText(zhCN.settings.appearance.wallpaperSettingNotice)).toBeNull();
    expect(screen.getByText(zhCN.settings.appearance.wallpaperSetNotice)).toBeTruthy();
  });

  it("lc112_the_wallpaper_changes_with_closed_settings", async () => {
    const port = makeSettingsPort();
    let api!: { setWallpaperFromEntry: (id: string) => Promise<void>; wallpaperSrc: string; settingsOpen: boolean };

    render(
      <FeedbackProvider dismissLabel="关闭">
        <FeedbackHarness port={port} onReady={(next) => { api = next; }} />
      </FeedbackProvider>,
    );
    await act(async () => {
      await Promise.resolve();
    });

    expect(api.settingsOpen).toBe(false);
    await act(async () => {
      await api.setWallpaperFromEntry("img-closed");
    });

    expect(port.wallpaperFromEntry).toHaveBeenCalledWith({ expectedSessionId: "s1", entryId: "img-closed" });
    expect(port.update).toHaveBeenCalledWith({
      expectedSessionId: "s1",
      key: "appearance.wallpaper",
      value: {
        kind: "wallpaper",
        value: {
          kind: "custom",
          token: "entry-img-closed",
          displayName: "img-closed.jpg",
          previewUrl: "http://mypikpak-wallpaper.localhost/entry-img-closed",
        },
      },
    });
    expect(api.wallpaperSrc).toBe("http://mypikpak-wallpaper.localhost/entry-img-closed");
  });

  it("lc112_a_failure_keeps_the_old_wallpaper_and_says_so", async () => {
    const initialWallpaper: SettingsValues["appearance.wallpaper"] = {
      kind: "custom",
      token: "old-token",
      displayName: "old.jpg",
      previewUrl: "http://mypikpak-wallpaper.localhost/old-token",
    };
    const port = makeSettingsPort({
      get: vi.fn(async () => makeSnapshot(initialWallpaper)),
      wallpaperFromEntry: vi.fn(async () => {
        throw { code: "image_capped" };
      }),
    });
    let api!: { setWallpaperFromEntry: (id: string) => Promise<void>; wallpaperSrc: string; settingsOpen: boolean };

    render(
      <FeedbackProvider dismissLabel="关闭">
        <FeedbackHarness port={port} onReady={(next) => { api = next; }} />
      </FeedbackProvider>,
    );
    await act(async () => {
      await Promise.resolve();
    });
    expect(api.wallpaperSrc).toBe("http://mypikpak-wallpaper.localhost/old-token");

    await act(async () => {
      await api.setWallpaperFromEntry("too-big");
    });

    expect(port.update).not.toHaveBeenCalled();
    expect(api.wallpaperSrc).toBe("http://mypikpak-wallpaper.localhost/old-token");
    expect(screen.getByText(zhCN.settings.appearance.wallpaperSetFailedNotice)).toBeTruthy();
  });

  it("lc112_the_last_click_wins", async () => {
    const first = deferred<PickWallpaperResult>();
    const second = deferred<PickWallpaperResult>();
    const picked = deferred<PickWallpaperResult>();
    const update = vi.fn(async ({ value }) => ({ status: "applied" as const, value }));
    const port = makeSettingsPort({
      update,
      wallpaperFromEntry: vi.fn(({ entryId }) => (entryId === "img-1" ? first.promise : second.promise)),
      pickWallpaper: vi.fn(() => picked.promise),
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <FeedbackProvider dismissLabel="关闭">{children}</FeedbackProvider>
    );
    const { result } = renderHook(
      () => useSettings({ port, sessionId: "s1", open: false }),
      { wrapper },
    );
    await act(async () => {
      await Promise.resolve();
    });

    let p1!: Promise<"applied" | "failed" | "superseded">;
    let p2!: Promise<"applied" | "failed" | "superseded">;
    act(() => {
      p1 = result.current.wallpaperFromEntry("img-1");
      p2 = result.current.wallpaperFromEntry("img-2");
    });

    await act(async () => {
      second.resolve({
        cancelled: false,
        token: "tok-2",
        displayName: "two.jpg",
        previewUrl: "http://mypikpak-wallpaper.localhost/tok-2",
      });
      expect(await p2).toBe("applied");
    });

    await act(async () => {
      first.resolve({
        cancelled: false,
        token: "tok-1",
        displayName: "one.jpg",
        previewUrl: "http://mypikpak-wallpaper.localhost/tok-1",
      });
      expect(await p1).toBe("superseded");
    });

    expect(update).toHaveBeenCalledTimes(1);
    expect(update).toHaveBeenLastCalledWith({
      expectedSessionId: "s1",
      key: "appearance.wallpaper",
      value: {
        kind: "wallpaper",
        value: {
          kind: "custom",
          token: "tok-2",
          displayName: "two.jpg",
          previewUrl: "http://mypikpak-wallpaper.localhost/tok-2",
        },
      },
    });

    let p3!: Promise<"applied" | "failed" | "superseded">;
    let pPick!: Promise<void>;
    const third = deferred<PickWallpaperResult>();
    vi.mocked(port.wallpaperFromEntry!).mockImplementationOnce(() => third.promise);
    act(() => {
      p3 = result.current.wallpaperFromEntry("img-3");
      pPick = result.current.pickWallpaper();
    });

    await act(async () => {
      picked.resolve({
        cancelled: false,
        token: "tok-pick",
        displayName: "pick.jpg",
        previewUrl: "http://mypikpak-wallpaper.localhost/tok-pick",
      });
      await pPick;
    });
    await act(async () => {
      third.resolve({
        cancelled: false,
        token: "tok-3",
        displayName: "three.jpg",
        previewUrl: "http://mypikpak-wallpaper.localhost/tok-3",
      });
      expect(await p3).toBe("superseded");
    });

    expect(update).toHaveBeenCalledTimes(2);
    expect(update).toHaveBeenLastCalledWith({
      expectedSessionId: "s1",
      key: "appearance.wallpaper",
      value: {
        kind: "wallpaper",
        value: {
          kind: "custom",
          token: "tok-pick",
          displayName: "pick.jpg",
          previewUrl: "http://mypikpak-wallpaper.localhost/tok-pick",
        },
      },
    });
  });

  it("lc112_a_replaced_click_leaves_no_notice", async () => {
    const first = deferred<PickWallpaperResult>();
    const second = deferred<PickWallpaperResult>();
    const third = deferred<PickWallpaperResult>();
    const pick = deferred<PickWallpaperResult>();
    const port = makeSettingsPort({
      wallpaperFromEntry: vi.fn(({ entryId }) => {
        if (entryId === "img-1") return first.promise;
        if (entryId === "img-2") return second.promise;
        return third.promise;
      }),
      pickWallpaper: vi.fn(() => pick.promise),
    });
    let api!: {
      setWallpaperFromEntry: (id: string) => Promise<void>;
      pickWallpaper: () => Promise<void>;
      wallpaperSrc: string;
      settingsOpen: boolean;
    };

    render(
      <FeedbackProvider dismissLabel="关闭">
        <FeedbackHarness port={port} onReady={(next) => { api = next; }} />
      </FeedbackProvider>,
    );
    await act(async () => {
      await Promise.resolve();
    });

    // Case 1: replaced by a choice in settings (even when the picker is cancelled).
    let p1!: Promise<void>;
    let pPick!: Promise<void>;
    act(() => {
      p1 = api.setWallpaperFromEntry("img-1");
    });
    expect(screen.getByText(zhCN.settings.appearance.wallpaperSettingNotice)).toBeTruthy();

    act(() => {
      pPick = api.pickWallpaper();
    });
    await act(async () => {
      pick.resolve({ cancelled: true });
      await pPick;
    });
    await act(async () => {
      first.resolve({
        cancelled: false,
        token: "tok-1",
        displayName: "one.jpg",
        previewUrl: "http://mypikpak-wallpaper.localhost/tok-1",
      });
      await p1;
    });
    expect(screen.queryByText(zhCN.settings.appearance.wallpaperSettingNotice)).toBeNull();
    expect(screen.queryByText(zhCN.settings.appearance.wallpaperSetNotice)).toBeNull();

    // Case 2: replaced by a second picture click; the second notice stays until it finishes.
    let p2!: Promise<void>;
    let p3!: Promise<void>;
    act(() => {
      p2 = api.setWallpaperFromEntry("img-2");
    });
    expect(screen.getByText(zhCN.settings.appearance.wallpaperSettingNotice)).toBeTruthy();
    act(() => {
      p3 = api.setWallpaperFromEntry("img-3");
    });
    await act(async () => {
      second.resolve({
        cancelled: false,
        token: "tok-2",
        displayName: "two.jpg",
        previewUrl: "http://mypikpak-wallpaper.localhost/tok-2",
      });
      await p2;
    });
    expect(screen.getByText(zhCN.settings.appearance.wallpaperSettingNotice)).toBeTruthy();
    expect(screen.queryByText(zhCN.settings.appearance.wallpaperSetNotice)).toBeNull();

    await act(async () => {
      third.resolve({
        cancelled: false,
        token: "tok-3",
        displayName: "three.jpg",
        previewUrl: "http://mypikpak-wallpaper.localhost/tok-3",
      });
      await p3;
    });
    expect(screen.queryByText(zhCN.settings.appearance.wallpaperSettingNotice)).toBeNull();
    expect(screen.getByText(zhCN.settings.appearance.wallpaperSetNotice)).toBeTruthy();
  });

  it("lc112_the_entry_does_not_render_the_pages_again", async () => {
    const port = makeSettingsPort();
    const publishFeedback = vi.fn();
    const wrapper = ({ children }: { children: ReactNode }) => (
      <FeedbackProvider dismissLabel="关闭">{children}</FeedbackProvider>
    );
    const { result, rerender } = renderHook(
      ({ sessionId }: { sessionId: string }) => usePreferences({
        sessionId,
        settingsPort: port,
        publishFeedback,
      }),
      { wrapper, initialProps: { sessionId: "s1" } },
    );
    await act(async () => {
      await Promise.resolve();
    });

    const firstCallback = result.current.setWallpaperFromEntry;
    rerender({ sessionId: "s1" });
    expect(result.current.setWallpaperFromEntry).toBe(firstCallback);
  });
});
