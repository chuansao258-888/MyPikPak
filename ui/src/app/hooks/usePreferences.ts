import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import defaultWallpaperImg, { resolveBuiltinWallpaper } from "../../assets/wallpaper";
import { useOptionalFeedback, type IconName, type SidebarToolEntry } from "../../components";
import { WORKSPACE_KEYS } from "../../components/shortcuts";
import { useSettings, type LiveAppearance, type SettingsPort } from "../../features/settings";
import { transparencyToGlassAlphaScale } from "../../features/settings";
import type { AccountPort } from "../../features/account";
import { zhCN } from "../../locales/zh-CN";
import { useWallpaperInk } from "./useWallpaperInk";

interface UsePreferencesOptions {
  sessionId: string | undefined;
  settingsPort?: SettingsPort;
  accountPort?: AccountPort;
  publishFeedback: (message: string, icon?: IconName) => void;
}

export function usePreferences({
  sessionId,
  settingsPort,
  accountPort,
  publishFeedback,
}: UsePreferencesOptions) {
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsOrigin, setSettingsOrigin] = useState<HTMLElement | null>(null);
  const [accountOpen, setAccountOpen] = useState(false);
  const [accountOrigin, setAccountOrigin] = useState<HTMLElement | null>(null);
  const [askBeforeDownload, setAskBeforeDownload] = useState(true);
  const [clipboardShare, setClipboardShare] = useState(true);
  const [clipboardMagnet, setClipboardMagnet] = useState(true);
  const [wallpaperFallback, setWallpaperFallback] = useState(false);
  const [liveAppearance, setLiveAppearance] = useState<LiveAppearance>({
    wallpaper: { kind: "default" },
    blur: 0,
    brightness: 100,
    transparency: 50,
    sidebarBlur: 28,
  });

  const prevWallpaperRef = useRef<string>("default");
  const inlineFeedback = useOptionalFeedback();

  useEffect(() => {
    setSettingsOpen(false);
    setAccountOpen(false);
    setAskBeforeDownload(true);
    setClipboardShare(true);
    setClipboardMagnet(true);
    setWallpaperFallback(false);
    prevWallpaperRef.current = "default";
    setLiveAppearance({ wallpaper: { kind: "default" }, blur: 0, brightness: 100, transparency: 50, sidebarBlur: 28 });
  }, [sessionId]);

  const glassAlphaScale = transparencyToGlassAlphaScale(liveAppearance.transparency);
  useEffect(() => {
    const root = document.documentElement;
    root.style.setProperty("--glass-alpha-scale", String(glassAlphaScale));
    if (glassAlphaScale < 0.6) {
      root.setAttribute("data-glass-thin", "true");
    } else {
      root.removeAttribute("data-glass-thin");
    }
    return () => {
      root.style.removeProperty("--glass-alpha-scale");
      root.removeAttribute("data-glass-thin");
    };
  }, [glassAlphaScale]);

  useEffect(() => {
    const root = document.documentElement;
    root.style.setProperty("--sidebar-blur", String(liveAppearance.sidebarBlur));
    return () => {
      root.style.removeProperty("--sidebar-blur");
    };
  }, [liveAppearance.sidebarBlur]);

  const handleLiveAppearance = useCallback((next: LiveAppearance) => {
    const key =
      next.wallpaper.kind === "custom"
        ? `custom:${next.wallpaper.token}:${next.wallpaper.previewUrl ?? ""}`
        : next.wallpaper.kind === "builtin"
          ? `builtin:${next.wallpaper.id}`
          : "default";
    if (prevWallpaperRef.current !== key) {
      prevWallpaperRef.current = key;
      setWallpaperFallback(false);
    }
    setLiveAppearance(next);
  }, []);

  const settings = useSettings({
    port: settingsPort,
    sessionId,
    open: settingsOpen,
    onLiveAppearance: handleLiveAppearance,
    onAskBeforeDownloadChanged: setAskBeforeDownload,
    onClipboardShareChanged: setClipboardShare,
    onClipboardMagnetChanged: setClipboardMagnet,
  });

  const handleWallpaperError = useCallback(() => {
    if (liveAppearance.wallpaper.kind !== "custom" || wallpaperFallback) return;
    setWallpaperFallback(true);
    const message = zhCN.settings.appearance.wallpaperFallbackNotice;
    if (inlineFeedback) inlineFeedback.publish({ kind: "error", tone: "error", message, region: "app", replaceKey: "app-error" });
    else publishFeedback(message);
  }, [liveAppearance.wallpaper.kind, wallpaperFallback, publishFeedback, inlineFeedback]);

  const wallpaperSrc =
    !wallpaperFallback &&
    liveAppearance.wallpaper.kind === "custom" &&
    liveAppearance.wallpaper.previewUrl
      ? liveAppearance.wallpaper.previewUrl
      : liveAppearance.wallpaper.kind === "builtin"
        ? resolveBuiltinWallpaper(liveAppearance.wallpaper.id)
        : defaultWallpaperImg;
  useWallpaperInk(wallpaperSrc, liveAppearance.brightness, glassAlphaScale);

  const wallpaperStyle = useMemo<CSSProperties | undefined>(() => {
    if (liveAppearance.blur === 0 && liveAppearance.brightness === 100) {
      return undefined;
    }
    return {
      "--wallpaper-blur": `${liveAppearance.blur}px`,
      "--wallpaper-brightness": `${liveAppearance.brightness}%`,
      "--wallpaper-filter": `blur(${liveAppearance.blur}px) brightness(${liveAppearance.brightness}%)`,
    } as CSSProperties;
  }, [liveAppearance.blur, liveAppearance.brightness]);

  const sidebarFooterItems = useMemo(() => {
    const items: SidebarToolEntry[] = [];
    if (settingsPort) {
      items.push({
        id: "settings",
        label: zhCN.shell.navSettings,
        icon: "settings",
        shortcut: WORKSPACE_KEYS.settings,
        onSelect: (origin) => {
          setSettingsOrigin(origin);
          setSettingsOpen(true);
        },
      });
    }
    return items;
  }, [settingsPort]);

  const openSettings = useCallback((origin: HTMLElement | null) => {
    if (!settingsPort) return;
    setSettingsOrigin(origin);
    setSettingsOpen(true);
  }, [settingsPort]);

  const openAccount = useCallback((origin: HTMLElement | null) => {
    if (!accountPort) return;
    setAccountOrigin(origin);
    setAccountOpen(true);
  }, [accountPort]);

  return {
    settings,
    settingsOpen,
    setSettingsOpen,
    settingsOrigin,
    accountOpen,
    setAccountOpen,
    accountOrigin,
    openAccount,
    openSettings,
    askBeforeDownload,
    clipboardShare,
    clipboardMagnet,
    wallpaperSrc,
    wallpaperStyle,
    handleWallpaperError,
    sidebarFooterItems,
  };
}
