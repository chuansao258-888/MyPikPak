import { useCallback, useEffect, useRef, useState } from "react";
import { zhCN } from "../../../locales/zh-CN";
import { formatFixed } from "../../../domain/format";
import {
  applyCommittedUpdate,
  filterCategories,
  fromPreferenceValue,
  mergeLoadedValues,
  resolveFailureFeedback,
  sanitizeValueForState,
  toPreferenceValue,
  type KeyFeedback,
  type LiveAppearance,
} from "../state/helpers";
import type {
  ClearCacheResult,
  DiagnosticsStatus,
  PickWallpaperResult,
  PreferenceKey,
  ProxyPreference,
  SettingsApplyStatus,
  SettingsPort,
  SettingsSnapshot,
  SettingsValues,
  SubtitleAiStorage,
} from "../state/types";

export type WallpaperEntryOutcome = "applied" | "failed" | "superseded";

export type { KeyFeedback, LiveAppearance };
interface UseSettingsOptions {
  port?: SettingsPort;
  sessionId: string | undefined;
  open?: boolean;
  onLiveAppearance?: (appearance: LiveAppearance) => void;
  onAskBeforeDownloadChanged?: (ask: boolean) => void;
  onClipboardShareChanged?: (enabled: boolean) => void;
  onClipboardMagnetChanged?: (enabled: boolean) => void;
  /** SAI-R13: the answer to 「删除」, for the notice. */
  onSubtitleAiDeleted?: (ok: boolean) => void;
}
export function useSettings({
  port,
  sessionId,
  open = true,
  onLiveAppearance,
  onAskBeforeDownloadChanged,
  onClipboardShareChanged,
  onClipboardMagnetChanged,
  onSubtitleAiDeleted,
}: UseSettingsOptions) {
  const [snapshot, setSnapshot] = useState<SettingsSnapshot | null>(null);
  const [values, setValues] = useState<SettingsValues | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState(false);
  const [savingKeys, setSavingKeys] = useState<Partial<Record<PreferenceKey, boolean>>>({});
  const [feedback, setFeedback] = useState<Partial<Record<PreferenceKey, KeyFeedback>>>({});
  const [cacheClearing, setCacheClearing] = useState(false);
  const [cacheClearedMsg, setCacheClearedMsg] = useState<string | null>(null);
  const [diagnosticsStatus, setDiagnosticsStatus] = useState<DiagnosticsStatus | null>(null);
  const [diagnosticsBusy, setDiagnosticsBusy] = useState(false);
  const [diagnosticsError, setDiagnosticsError] = useState<string | null>(null);
  const [diagnosticsExporting, setDiagnosticsExporting] = useState(false);
  const [diagnosticsExportFolder, setDiagnosticsExportFolder] = useState<string | null>(null);
  const [diagnosticsExportError, setDiagnosticsExportError] = useState<string | null>(null);

  const [subtitleAi, setSubtitleAi] = useState<SubtitleAiStorage | null>(null);
  const subtitleAiDeletingRef = useRef(false);
  const onSubtitleAiDeletedRef = useRef(onSubtitleAiDeleted);
  onSubtitleAiDeletedRef.current = onSubtitleAiDeleted;

  const activeSessionRef = useRef<string | null>(sessionId ?? null);
  activeSessionRef.current = sessionId ?? null;
  const valuesRef = useRef<SettingsValues | null>(null);
  const committedValuesRef = useRef<SettingsValues | null>(null);
  const savingKeysRef = useRef<Partial<Record<PreferenceKey, boolean>>>({});
  const keySeqRef = useRef<Partial<Record<PreferenceKey, number>>>({});
  const committedSeqRef = useRef<Partial<Record<PreferenceKey, number>>>({});
  const wallpaperPickSeqRef = useRef(0);
  const loadingRef = useRef(false);
  const failedRef = useRef(false);
  const prevOpenRef = useRef(open);
  const savedTimersRef = useRef<Map<string, number>>(new Map());
  const onLiveAppearanceRef = useRef(onLiveAppearance);
  onLiveAppearanceRef.current = onLiveAppearance;
  const onAskRef = useRef(onAskBeforeDownloadChanged);
  onAskRef.current = onAskBeforeDownloadChanged;
  const onClipboardShareRef = useRef(onClipboardShareChanged);
  onClipboardShareRef.current = onClipboardShareChanged;
  const onClipboardMagnetRef = useRef(onClipboardMagnetChanged);
  onClipboardMagnetRef.current = onClipboardMagnetChanged;

  const setKeySaving = useCallback((key: PreferenceKey, saving: boolean) => {
    savingKeysRef.current = { ...savingKeysRef.current, [key]: saving };
    setSavingKeys((prev) => ({ ...prev, [key]: saving }));
  }, []);

  const clearSavedTimer = (key: string) => {
    const existing = savedTimersRef.current.get(key);
    if (existing !== undefined) {
      window.clearTimeout(existing);
      savedTimersRef.current.delete(key);
    }
  };

  useEffect(() => {
    return () => {
      for (const timer of savedTimersRef.current.values()) {
        window.clearTimeout(timer);
      }
      savedTimersRef.current.clear();
    };
  }, []);

  const syncAppearance = useCallback((nextValues: SettingsValues) => {
    onLiveAppearanceRef.current?.({
      wallpaper: nextValues["appearance.wallpaper"],
      blur: nextValues["appearance.blur"],
      brightness: nextValues["appearance.brightness"],
      transparency: nextValues["appearance.transparency"],
      sidebarBlur: nextValues["appearance.sidebar_blur"],
    });
  }, []);

  const load = useCallback(async () => {
    if (!port || !sessionId || loadingRef.current) return;
    const expected = sessionId;
    loadingRef.current = true;
    failedRef.current = false;
    setLoading(true);
    setLoadError(false);
    try {
      const next = await port.get({ expectedSessionId: expected });
      if (activeSessionRef.current !== expected) return;
      const { nextValues, nextCommitted } = mergeLoadedValues(
        next.summary.values,
        valuesRef.current,
        committedValuesRef.current,
        savingKeysRef.current,
      );
      setSnapshot(next);
      valuesRef.current = nextValues;
      committedValuesRef.current = nextCommitted;
      setValues(nextValues);
      syncAppearance(nextValues);
      onAskRef.current?.(nextValues["transfer.ask_before_download"]);
      onClipboardShareRef.current?.(nextValues["general.clipboard_share"]);
      onClipboardMagnetRef.current?.(nextValues["general.clipboard_magnet"]);
      if (port.getSubtitleAiStorage) {
        // No answer, no row. A reload during a deletion must not bring the row back.
        void port.getSubtitleAiStorage({ expectedSessionId: expected }).then((storage) => {
          if (activeSessionRef.current === expected && !subtitleAiDeletingRef.current) setSubtitleAi(storage);
        }).catch(() => {});
      }
      if (port.getDiagnosticsStatus) {
        void port.getDiagnosticsStatus().then((status) => {
          if (activeSessionRef.current === expected) {
            setDiagnosticsStatus(status);
          }
        }).catch(() => {});
      }
    } catch {
      if (activeSessionRef.current !== expected) return;
      failedRef.current = true;
      setLoadError(true);
    } finally {
      if (activeSessionRef.current === expected) {
        loadingRef.current = false;
        setLoading(false);
      }
    }
  }, [port, sessionId, syncAppearance]);

  useEffect(() => {
    setSnapshot(null);
    valuesRef.current = null;
    committedValuesRef.current = null;
    savingKeysRef.current = {};
    keySeqRef.current = {};
    committedSeqRef.current = {};
    wallpaperPickSeqRef.current = 0;
    loadingRef.current = false;
    failedRef.current = false;
    setValues(null);
    setSubtitleAi(null);
    subtitleAiDeletingRef.current = false;
    setLoading(false);
    setLoadError(false);
    setFeedback({});
    setSavingKeys({});
    setCacheClearing(false);
    setCacheClearedMsg(null);
    setDiagnosticsStatus(null);
    setDiagnosticsBusy(false);
    setDiagnosticsError(null);
    setDiagnosticsExporting(false);
    setDiagnosticsExportFolder(null);
    setDiagnosticsExportError(null);
    if (port && sessionId) {
      void load();
    }
  }, [port, sessionId, load]);

  useEffect(() => {
    const wasOpen = prevOpenRef.current;
    prevOpenRef.current = open;
    if (!wasOpen && open && port && sessionId && !loadingRef.current && !failedRef.current) {
      void load();
    }
  }, [open, port, sessionId, load]);

  const setKeyFeedback = useCallback((key: PreferenceKey, next: KeyFeedback | undefined) => {
    clearSavedTimer(key);
    setFeedback((prev) => {
      const copy = { ...prev };
      if (next) copy[key] = next;
      else delete copy[key];
      return copy;
    });
    if (next?.kind === "saved") {
      const timer = window.setTimeout(() => {
        setFeedback((prev) => {
          if (prev[key]?.kind !== "saved") return prev;
          const copy = { ...prev };
          delete copy[key];
          return copy;
        });
        savedTimersRef.current.delete(key);
      }, 1500);
      savedTimersRef.current.set(key, timer);
    }
  }, []);

  const previewAppearance = useCallback(
    (patch: Partial<LiveAppearance>) => {
      const current = valuesRef.current;
      if (!current) return;
      const next: SettingsValues = {
        ...current,
        ...(patch.wallpaper !== undefined ? { "appearance.wallpaper": patch.wallpaper } : {}),
        ...(patch.blur !== undefined ? { "appearance.blur": patch.blur } : {}),
        ...(patch.brightness !== undefined ? { "appearance.brightness": patch.brightness } : {}),
        ...(patch.transparency !== undefined ? { "appearance.transparency": patch.transparency } : {}),
        ...(patch.sidebarBlur !== undefined ? { "appearance.sidebar_blur": patch.sidebarBlur } : {}),
      };
      valuesRef.current = next;
      setValues(next);
      syncAppearance(next);
    },
    [syncAppearance],
  );

  const rollbackKey = useCallback(
    (key: PreferenceKey, fb: KeyFeedback) => {
      if (!committedValuesRef.current) return;
      const latestCommitted = committedValuesRef.current[key];
      const rolled = { ...(valuesRef.current ?? committedValuesRef.current), [key]: latestCommitted };
      valuesRef.current = rolled;
      setValues(rolled);
      syncAppearance(rolled);
      setKeyFeedback(key, fb);
    },
    [setKeyFeedback, syncAppearance],
  );

  const updatePreference = useCallback(
    async <K extends PreferenceKey>(key: K, nextValue: SettingsValues[K]): Promise<SettingsApplyStatus | null> => {
      if (!port || !sessionId || !committedValuesRef.current || !valuesRef.current) return null;
      const expected = sessionId;
      const seq = (keySeqRef.current[key] ?? 0) + 1;
      keySeqRef.current[key] = seq;

      const sanitized = sanitizeValueForState(key, nextValue);
      const optimistic = { ...valuesRef.current, [key]: sanitized };
      valuesRef.current = optimistic;
      setValues(optimistic);
      syncAppearance(optimistic);
      setKeySaving(key, true);
      clearSavedTimer(key);

      try {
        const result = await port.update({
          expectedSessionId: expected,
          key,
          value: toPreferenceValue(key, nextValue),
        });
        if (activeSessionRef.current !== expected) return null;
        const isLatest = keySeqRef.current[key] === seq;

        if (result.status === "applied" || result.status === "saved_requires_restart") {
          const finalValue = sanitizeValueForState(key, result.value ? fromPreferenceValue<K>(result.value) : sanitized);
          committedValuesRef.current = applyCommittedUpdate(key, seq, finalValue, committedSeqRef.current, committedValuesRef.current);
          if (!isLatest) return null;
          const committedNext = { ...(valuesRef.current ?? committedValuesRef.current), [key]: finalValue };
          valuesRef.current = committedNext;
          setValues(committedNext);
          syncAppearance(committedNext);
          if (key === "transfer.ask_before_download") onAskRef.current?.(finalValue as boolean);
          if (key === "general.clipboard_share") onClipboardShareRef.current?.(finalValue as boolean);
          if (key === "general.clipboard_magnet") onClipboardMagnetRef.current?.(finalValue as boolean);
          // UI-14: instant settings succeed silently (T0); only a restart requirement is announced.
          if (result.status === "saved_requires_restart") {
            setKeyFeedback(key, { kind: "requires_restart", message: zhCN.settings.requiresRestart });
          } else {
            setKeyFeedback(key, undefined);
          }
        } else {
          if (!isLatest) return null;
          rollbackKey(key, resolveFailureFeedback(result));
        }
        return result;
      } catch {
        if (activeSessionRef.current !== expected || keySeqRef.current[key] !== seq) return null;
        rollbackKey(key, { kind: "error", message: zhCN.settings.saveFailed });
        return null;
      } finally {
        if (activeSessionRef.current === expected && keySeqRef.current[key] === seq) {
          setKeySaving(key, false);
        }
      }
    },
    [port, sessionId, rollbackKey, setKeyFeedback, setKeySaving, syncAppearance],
  );

  const applyWallpaperPick = useCallback(
    async (
      expected: string,
      seq: number,
      loadWallpaper: () => Promise<PickWallpaperResult>,
    ): Promise<WallpaperEntryOutcome> => {
      try {
        const picked = await loadWallpaper();
        if (activeSessionRef.current !== expected || wallpaperPickSeqRef.current !== seq) return "superseded";
        if (picked.cancelled) {
          setKeySaving("appearance.wallpaper", false);
          return "superseded";
        }
        const status = await updatePreference("appearance.wallpaper", {
          kind: "custom",
          token: picked.token,
          displayName: picked.displayName,
          previewUrl: picked.previewUrl,
        });
        if (activeSessionRef.current !== expected || wallpaperPickSeqRef.current !== seq) return "superseded";
        if (status === null) return "superseded";
        return status.status === "applied" || status.status === "saved_requires_restart" ? "applied" : "failed";
      } catch {
        if (activeSessionRef.current !== expected || wallpaperPickSeqRef.current !== seq) return "superseded";
        setKeySaving("appearance.wallpaper", false);
        setKeyFeedback("appearance.wallpaper", { kind: "error", message: zhCN.settings.appearance.wallpaperPickError });
        return "failed";
      }
    },
    [setKeyFeedback, setKeySaving, updatePreference],
  );

  const pickWallpaper = useCallback(async () => {
    if (!port?.pickWallpaper || !sessionId) return;
    const expected = sessionId;
    const seq = ++wallpaperPickSeqRef.current;
    setKeySaving("appearance.wallpaper", true);
    await applyWallpaperPick(expected, seq, () => port.pickWallpaper!({ expectedSessionId: expected }));
  }, [applyWallpaperPick, port, sessionId, setKeySaving]);

  const wallpaperFromEntry = useCallback(async (entryId: string): Promise<WallpaperEntryOutcome> => {
    if (!port?.wallpaperFromEntry || !sessionId) return "failed";
    const expected = sessionId;
    const seq = ++wallpaperPickSeqRef.current;
    setKeySaving("appearance.wallpaper", true);
    return applyWallpaperPick(expected, seq, () => port.wallpaperFromEntry!({ expectedSessionId: expected, entryId }));
  }, [applyWallpaperPick, port, sessionId, setKeySaving]);

  const pickDirectory = useCallback(async () => {
    if (!port?.pickDirectory || !sessionId) return;
    const expected = sessionId;
    try {
      const picked = await port.pickDirectory({ expectedSessionId: expected });
      if (activeSessionRef.current !== expected || picked.cancelled) return;
      await updatePreference("download.default_directory", { grant: picked.grant, label: picked.label });
    } catch {
      if (activeSessionRef.current !== expected) return;
      setKeyFeedback("download.default_directory", { kind: "error", message: zhCN.settings.saveFailed });
    }
  }, [port, sessionId, setKeyFeedback, updatePreference]);

  const testAndSaveProxy = useCallback(
    async (draft: ProxyPreference, password: string): Promise<boolean> => {
      if (!port || !sessionId) return false;
      const expected = sessionId;
      const payload: ProxyPreference = password ? { ...draft, password } : { ...draft };
      setKeySaving("network.proxy", true);
      clearSavedTimer("network.proxy");
      try {
        let activeLabel = draft.activeLabel ?? (draft.mode === "none" ? "none" : "system");
        if (draft.mode === "http" || draft.mode === "socks5") {
          if (!port.testProxy) return false;
          const testRes = await port.testProxy({ expectedSessionId: expected, proxy: payload });
          if (activeSessionRef.current !== expected) return false;
          if (!testRes.ok) {
            setKeySaving("network.proxy", false);
            setKeyFeedback("network.proxy", { kind: "proxy_test_failed", message: zhCN.settings.proxy.testFailed(testRes.code, testRes.activeConfigLabel) });
            return false;
          }
          activeLabel = testRes.label;
        }
        const saveRes = await updatePreference("network.proxy", {
          ...payload,
          hasPassword: draft.clearPassword ? false : Boolean(password || draft.hasPassword),
          activeLabel,
        });
        return saveRes?.status === "applied" || saveRes?.status === "saved_requires_restart";
      } catch {
        if (activeSessionRef.current !== expected) return false;
        setKeySaving("network.proxy", false);
        setKeyFeedback("network.proxy", { kind: "error", message: zhCN.settings.saveFailed });
        return false;
      }
    },
    [port, sessionId, setKeyFeedback, setKeySaving, updatePreference],
  );

  const deleteSubtitleAi = useCallback(async () => {
    if (!port?.deleteSubtitleAiParts || !sessionId || !subtitleAi || subtitleAiDeletingRef.current) return;
    const expected = sessionId;
    const before = subtitleAi;
    subtitleAiDeletingRef.current = true;
    setSubtitleAi(null);
    let ok = true;
    try {
      await port.deleteSubtitleAiParts({ expectedSessionId: expected });
    } catch {
      ok = false;
    }
    if (activeSessionRef.current !== expected) return;
    subtitleAiDeletingRef.current = false;
    if (!ok) setSubtitleAi(before);
    onSubtitleAiDeletedRef.current?.(ok);
  }, [port, sessionId, subtitleAi]);

  const clearCache = useCallback(async (): Promise<ClearCacheResult | null> => {
    if (!port?.clearCache || !sessionId || cacheClearing) return null;
    const expected = sessionId;
    setCacheClearing(true);
    setCacheClearedMsg(null);
    try {
      const result = await port.clearCache({ expectedSessionId: expected });
      if (activeSessionRef.current !== expected) return null;
      setSnapshot((prev) => (prev ? { ...prev, summary: { ...prev.summary, cacheBytes: 0 } } : prev));
      const mb = formatFixed(result.cacheBytes / (1024 * 1024), 1);
      setCacheClearedMsg(zhCN.settings.notifications.clearCacheDone(`${mb} MB`));
      return result;
    } catch {
      if (activeSessionRef.current !== expected) return null;
      setCacheClearedMsg(zhCN.settings.saveFailed);
      return null;
    } finally {
      if (activeSessionRef.current === expected) setCacheClearing(false);
    }
  }, [port, sessionId, cacheClearing]);

  const openLogsDir = useCallback(async () => {
    if (!port?.openLogsDir) return;
    setDiagnosticsError(null);
    try {
      await port.openLogsDir();
    } catch {
      setDiagnosticsError(zhCN.settings.about.openLogsError);
    }
  }, [port]);

  const setDebugLogging = useCallback(
    async (enabled: boolean) => {
      if (!port?.setDebugLogging || diagnosticsBusy) return;
      setDiagnosticsBusy(true);
      setDiagnosticsError(null);
      try {
        const next = await port.setDebugLogging(enabled);
        setDiagnosticsStatus(next);
      } catch {
        setDiagnosticsError(zhCN.settings.about.debugLoggingError);
      } finally {
        setDiagnosticsBusy(false);
      }
    },
    [port, diagnosticsBusy],
  );

  const exportDiagnosticsBundle = useCallback(async () => {
    if (!port?.exportDiagnosticsBundle || diagnosticsExporting) return;
    const expected = activeSessionRef.current;
    setDiagnosticsExporting(true);
    setDiagnosticsExportFolder(null);
    setDiagnosticsExportError(null);
    try {
      const result = await port.exportDiagnosticsBundle();
      if (activeSessionRef.current !== expected) return;
      setDiagnosticsExportFolder(result.folderLabel);
    } catch {
      if (activeSessionRef.current !== expected) return;
      setDiagnosticsExportFolder(null);
      setDiagnosticsExportError(zhCN.settings.about.exportError);
    } finally {
      if (activeSessionRef.current === expected) {
        setDiagnosticsExporting(false);
      }
    }
  }, [port, diagnosticsExporting]);

  const categories = port && snapshot ? filterCategories(snapshot.categories, port, snapshot) : [];

  return {
    snapshot,
    values,
    categories,
    loading,
    loadError,
    savingKeys,
    feedback,
    subtitleAi,
    deleteSubtitleAi,
    cacheClearing,
    cacheClearedMsg,
    diagnosticsStatus,
    diagnosticsBusy,
    diagnosticsError,
    diagnosticsExporting,
    diagnosticsExportFolder,
    diagnosticsExportError,
    reload: load,
    updatePreference,
    previewAppearance,
    pickWallpaper,
    wallpaperFromEntry,
    pickDirectory,
    testAndSaveProxy,
    clearCache,
    openLogsDir,
    setDebugLogging,
    exportDiagnosticsBundle,
  };
}
