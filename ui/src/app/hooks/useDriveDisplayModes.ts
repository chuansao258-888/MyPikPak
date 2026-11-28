import { useCallback, useEffect, useRef, useState } from "react";
import {
  GLOBAL_DISPLAY_KEY,
  resolveDisplayMode,
  type DriveDisplayModesController,
  type DriveDisplaySetInput,
  type DrivePort,
  type DriveSortDirection,
  type DriveSortField,
  type DriveViewType,
  type FolderDisplayMode,
} from "../../features/files";

const SAVE_DEBOUNCE_MS = 300;

interface UseDriveDisplayModesOptions {
  sessionId: string | undefined;
  drivePort: DrivePort;
}

export type { DriveDisplayModesController };

export function useDriveDisplayModes({
  sessionId,
  drivePort,
}: UseDriveDisplayModesOptions): DriveDisplayModesController {
  const mapRef = useRef<Map<string, FolderDisplayMode>>(new Map());
  const timersRef = useRef<Map<string, number>>(new Map());
  const pendingRef = useRef<Map<string, DriveDisplaySetInput>>(new Map());
  const sessionRef = useRef<string | undefined>(sessionId);
  sessionRef.current = sessionId;
  const drivePortRef = useRef(drivePort);
  drivePortRef.current = drivePort;
  const [loaded, setLoaded] = useState(false);
  const [version, setVersion] = useState(0);

  const clearPendingTimers = useCallback(() => {
    for (const timer of timersRef.current.values()) {
      window.clearTimeout(timer);
    }
    timersRef.current.clear();
    pendingRef.current.clear();
  }, []);

  useEffect(() => {
    clearPendingTimers();
    mapRef.current = new Map();
    setLoaded(false);
    setVersion((v) => v + 1);
    if (!sessionId || !drivePortRef.current.displayList) {
      setLoaded(true);
      return;
    }
    const expected = sessionId;
    let cancelled = false;
    void drivePortRef.current.displayList({ expectedSessionId: expected }).then(
      (res) => {
        if (cancelled || sessionRef.current !== expected) return;
        const next = new Map<string, FolderDisplayMode>();
        for (const entry of res.entries) {
          next.set(entry.folderKey, entry);
        }
        mapRef.current = next;
        setLoaded(true);
        setVersion((v) => v + 1);
      },
      () => {
        if (cancelled || sessionRef.current !== expected) return;
        setLoaded(true);
      },
    );
    return () => {
      cancelled = true;
      clearPendingTimers();
    };
  }, [sessionId, clearPendingTimers]);

  const scheduleSet = useCallback((targetKey: string, patch: Omit<DriveDisplaySetInput, "expectedSessionId" | "folderKey">) => {
    const expected = sessionRef.current;
    const setFn = drivePortRef.current.displaySet;
    if (!expected || !setFn) return;
    const prevPending = pendingRef.current.get(targetKey);
    const merged: DriveDisplaySetInput = {
      ...prevPending,
      ...patch,
      expectedSessionId: expected,
      folderKey: targetKey,
    };
    pendingRef.current.set(targetKey, merged);
    const prevTimer = timersRef.current.get(targetKey);
    if (prevTimer !== undefined) {
      window.clearTimeout(prevTimer);
    }
    const timer = window.setTimeout(() => {
      timersRef.current.delete(targetKey);
      const payload = pendingRef.current.get(targetKey);
      pendingRef.current.delete(targetKey);
      if (!payload || sessionRef.current !== payload.expectedSessionId) return;
      void setFn(payload).then(undefined, () => undefined);
    }, SAVE_DEBOUNCE_MS);
    timersRef.current.set(targetKey, timer);
  }, []);

  const upsertLocal = useCallback((targetKey: string, patch: Partial<FolderDisplayMode>) => {
    const next = new Map(mapRef.current);
    const prev = next.get(targetKey);
    next.set(targetKey, {
      folderKey: targetKey,
      sortField: patch.sortField !== undefined ? patch.sortField : (prev?.sortField ?? null),
      sortDirection: patch.sortDirection !== undefined ? patch.sortDirection : (prev?.sortDirection ?? null),
      pinFoldersTop: patch.pinFoldersTop !== undefined ? patch.pinFoldersTop : (prev?.pinFoldersTop ?? null),
      viewType: patch.viewType !== undefined ? patch.viewType : (prev?.viewType ?? null),
      orderSettingGlobal: patch.orderSettingGlobal ?? prev?.orderSettingGlobal ?? false,
      viewSettingGlobal: patch.viewSettingGlobal ?? prev?.viewSettingGlobal ?? false,
      updatedAtMs: Date.now(),
    });
    mapRef.current = next;
    setVersion((v) => v + 1);
  }, []);

  const resolve = useCallback(
    (folderKey: string) => resolveDisplayMode(mapRef.current, folderKey),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [version],
  );

  const saveSort = useCallback(
    (
      folderKey: string,
      sort: { sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean },
    ) => {
      const global = mapRef.current.get(GLOBAL_DISPLAY_KEY);
      const targetKey = global?.orderSettingGlobal ? GLOBAL_DISPLAY_KEY : folderKey;
      upsertLocal(targetKey, {
        sortField: sort.sortField,
        sortDirection: sort.sortDirection,
        pinFoldersTop: sort.foldersFirst,
      });
      scheduleSet(targetKey, {
        sortField: sort.sortField,
        sortDirection: sort.sortDirection,
        pinFoldersTop: sort.foldersFirst,
      });
    },
    [scheduleSet, upsertLocal],
  );

  const saveView = useCallback(
    (folderKey: string, viewMode: DriveViewType) => {
      const global = mapRef.current.get(GLOBAL_DISPLAY_KEY);
      const targetKey = global?.viewSettingGlobal ? GLOBAL_DISPLAY_KEY : folderKey;
      upsertLocal(targetKey, { viewType: viewMode });
      scheduleSet(targetKey, { viewType: viewMode });
    },
    [scheduleSet, upsertLocal],
  );

  const toggleOrderGlobal = useCallback(
    (currentSort: { sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean }) => {
      const prevGlobal = mapRef.current.get(GLOBAL_DISPLAY_KEY)?.orderSettingGlobal ?? false;
      const nextGlobal = !prevGlobal;
      upsertLocal(GLOBAL_DISPLAY_KEY, {
        orderSettingGlobal: nextGlobal,
        ...(nextGlobal
          ? {
              sortField: currentSort.sortField,
              sortDirection: currentSort.sortDirection,
              pinFoldersTop: currentSort.foldersFirst,
            }
          : {}),
      });
      const expected = sessionRef.current;
      const setFn = drivePortRef.current.displaySet;
      if (expected && setFn) {
        void setFn({
          expectedSessionId: expected,
          folderKey: GLOBAL_DISPLAY_KEY,
          orderSettingGlobal: nextGlobal,
          ...(nextGlobal
            ? {
                sortField: currentSort.sortField,
                sortDirection: currentSort.sortDirection,
                pinFoldersTop: currentSort.foldersFirst,
              }
            : {}),
        }).then(undefined, () => undefined);
      }
    },
    [upsertLocal],
  );

  const toggleViewGlobal = useCallback(
    (currentView: DriveViewType) => {
      const prevGlobal = mapRef.current.get(GLOBAL_DISPLAY_KEY)?.viewSettingGlobal ?? false;
      const nextGlobal = !prevGlobal;
      upsertLocal(GLOBAL_DISPLAY_KEY, {
        viewSettingGlobal: nextGlobal,
        ...(nextGlobal ? { viewType: currentView } : {}),
      });
      const expected = sessionRef.current;
      const setFn = drivePortRef.current.displaySet;
      if (expected && setFn) {
        void setFn({
          expectedSessionId: expected,
          folderKey: GLOBAL_DISPLAY_KEY,
          viewSettingGlobal: nextGlobal,
          ...(nextGlobal ? { viewType: currentView } : {}),
        }).then(undefined, () => undefined);
      }
    },
    [upsertLocal],
  );

  const flush = useCallback(
    (folderKey: string): Promise<void> => {
      const setFn = drivePortRef.current.displaySet;
      if (!setFn) return Promise.resolve();
      const keys = folderKey === GLOBAL_DISPLAY_KEY
        ? [GLOBAL_DISPLAY_KEY]
        : [folderKey, GLOBAL_DISPLAY_KEY];
      const promises: Promise<void>[] = [];
      for (const key of keys) {
        const timer = timersRef.current.get(key);
        if (timer !== undefined) {
          window.clearTimeout(timer);
          timersRef.current.delete(key);
        }
        const payload = pendingRef.current.get(key);
        pendingRef.current.delete(key);
        if (payload && sessionRef.current === payload.expectedSessionId) {
          promises.push(setFn(payload).then(() => undefined, () => undefined));
        }
      }
      return promises.length > 0 ? Promise.all(promises).then(() => undefined) : Promise.resolve();
    },
    [],
  );

  return {
    loaded,
    version,
    resolve,
    saveSort,
    saveView,
    toggleOrderGlobal,
    toggleViewGlobal,
    flush,
  };
}
