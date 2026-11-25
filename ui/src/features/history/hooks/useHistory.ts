import { useCallback, useEffect, useRef, useState } from "react";
import { zhCN } from "../../../locales/zh-CN";
import type {
  HistoryClearScope,
  HistoryEntry,
  HistoryFilter,
  HistoryPort,
  HistoryPortError,
  HistoryViewMode,
} from "../state/types";

export interface ClearConfirmState {
  scope: HistoryClearScope;
  entryName?: string;
  token: string | null;
  affectedCount: number | null;
  loadingToken: boolean;
  submitting: boolean;
  notice: string | null;
  origin: HTMLElement | null;
}

export interface UseHistoryOptions {
  port: HistoryPort;
  sessionId: string;
  reloadToken?: number;
  onSessionChanged?: (error: HistoryPortError, expectedSessionId: string) => void;
  onPublishFeedback?: (message: string, icon?: "check" | "alert") => void;
}

function applyFilter(entries: readonly HistoryEntry[], filter: HistoryFilter): HistoryEntry[] {
  if (filter === "all") return [...entries];
  return entries.filter((entry) => entry.status === filter);
}

export function useHistory({
  port,
  sessionId,
  reloadToken = 0,
  onSessionChanged,
  onPublishFeedback,
}: UseHistoryOptions) {
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [filter, setFilter] = useState<HistoryFilter>("all");
  const [viewMode, setViewMode] = useState<HistoryViewMode>("list");
  const [loadStatus, setLoadStatus] = useState<"loading" | "ready" | "error">("loading");
  const [error, setError] = useState<HistoryPortError | null>(null);
  const [confirm, setConfirm] = useState<ClearConfirmState | null>(null);

  const activeSessionIdRef = useRef(sessionId);
  activeSessionIdRef.current = sessionId;
  const listSeqRef = useRef(0);
  const tokenSeqRef = useRef(0);
  const clearSeqRef = useRef(0);
  const filterRef = useRef<HistoryFilter>("all");
  filterRef.current = filter;
  const portRef = useRef(port);
  portRef.current = port;

  const loadList = useCallback(
    async (
      reqFilter: HistoryFilter,
      reqSessionId: string,
      readViewPrefFirst: boolean,
    ) => {
      const seq = ++listSeqRef.current;
      setLoadStatus("loading");
      setError(null);

      try {
        let resolvedFilter: HistoryFilter = reqFilter;
        if (readViewPrefFirst && portRef.current.getView) {
          const pref = await portRef.current
            .getView({ expectedSessionId: reqSessionId })
            .catch(() => null);
          if (
            activeSessionIdRef.current !== reqSessionId ||
            listSeqRef.current !== seq
          ) {
            return;
          }
          if (pref?.viewMode === "list" || pref?.viewMode === "grid") {
            setViewMode(pref.viewMode);
          }
          if (
            pref?.filter === "all" ||
            pref?.filter === "resumable" ||
            pref?.filter === "unavailable"
          ) {
            resolvedFilter = pref.filter;
            setFilter(resolvedFilter);
          }
        }

        const result = await portRef.current.list({
          filter: resolvedFilter,
          expectedSessionId: reqSessionId,
        });
        if (
          activeSessionIdRef.current !== reqSessionId ||
          listSeqRef.current !== seq
        ) {
          return;
        }

        if (readViewPrefFirst && !portRef.current.getView && result.view) {
          if (result.view.viewMode === "list" || result.view.viewMode === "grid") {
            setViewMode(result.view.viewMode);
          }
          if (
            result.view.filter === "all" ||
            result.view.filter === "resumable" ||
            result.view.filter === "unavailable"
          ) {
            setFilter(result.view.filter);
          }
        }

        setEntries(result.entries);
        setLoadStatus("ready");
      } catch (err) {
        if (
          activeSessionIdRef.current !== reqSessionId ||
          listSeqRef.current !== seq
        ) {
          return;
        }
        const parsed = normalizeHistoryError(err);
        if (parsed.code === "session_changed" || parsed.code === "stale_session") {
          onSessionChanged?.(parsed, reqSessionId);
          return;
        }
        setError(parsed);
        setLoadStatus("error");
      }
    },
    [onSessionChanged],
  );

  useEffect(() => {
    listSeqRef.current += 1;
    tokenSeqRef.current += 1;
    clearSeqRef.current += 1;
    setEntries([]);
    setFilter("all");
    setViewMode("list");
    setError(null);
    setConfirm(null);
    void loadList("all", sessionId, true);

    return () => {
      listSeqRef.current += 1;
      tokenSeqRef.current += 1;
      clearSeqRef.current += 1;
    };
  }, [sessionId, loadList]);

  const changeFilter = useCallback(
    (nextFilter: HistoryFilter) => {
      if (nextFilter === filter) return;
      const prevFilter = filter;
      const reqSessionId = activeSessionIdRef.current;
      setFilter(nextFilter);
      void loadList(nextFilter, reqSessionId, false);
      if (portRef.current.setView) {
        void portRef.current
          .setView({ viewMode, filter: nextFilter, expectedSessionId: reqSessionId })
          .catch(() => {
            if (activeSessionIdRef.current !== reqSessionId) return;
            setFilter(prevFilter);
            void loadList(prevFilter, reqSessionId, false);
            onPublishFeedback?.(zhCN.history.viewSaveFailedNotice, "alert");
          });
      }
    },
    [filter, viewMode, loadList, onPublishFeedback],
  );

  const changeViewMode = useCallback(
    (nextMode: HistoryViewMode) => {
      if (nextMode === viewMode) return;
      const prevMode = viewMode;
      const reqSessionId = activeSessionIdRef.current;
      setViewMode(nextMode);
      if (portRef.current.setView) {
        void portRef.current
          .setView({ viewMode: nextMode, filter, expectedSessionId: reqSessionId })
          .catch(() => {
            if (activeSessionIdRef.current !== reqSessionId) return;
            setViewMode(prevMode);
            onPublishFeedback?.(zhCN.history.viewSaveFailedNotice, "alert");
          });
      }
    },
    [viewMode, filter, onPublishFeedback],
  );

  const retryLoad = useCallback(() => {
    void loadList(filter, activeSessionIdRef.current, false);
  }, [filter, loadList]);

  const lastReloadTokenRef = useRef(reloadToken);
  useEffect(() => {
    if (reloadToken === 0 || reloadToken === lastReloadTokenRef.current) return;
    lastReloadTokenRef.current = reloadToken;
    void loadList(filterRef.current, activeSessionIdRef.current, false);
  }, [reloadToken, loadList]);

  const requestClearToken = useCallback(
    async (
      scope: HistoryClearScope,
      reqSessionId: string,
      notice: string | null,
    ) => {
      const seq = ++tokenSeqRef.current;
      try {
        const res = await portRef.current.issueClearToken({
          scope,
          expectedSessionId: reqSessionId,
        });
        if (
          activeSessionIdRef.current !== reqSessionId ||
          tokenSeqRef.current !== seq
        ) {
          return;
        }
        setConfirm((prev) =>
          prev
            ? {
                ...prev,
                token: res.token,
                affectedCount: res.affectedCount,
                loadingToken: false,
                notice,
              }
            : null,
        );
      } catch (err) {
        if (
          activeSessionIdRef.current !== reqSessionId ||
          tokenSeqRef.current !== seq
        ) {
          return;
        }
        const parsed = normalizeHistoryError(err);
        if (parsed.code === "session_changed" || parsed.code === "stale_session") {
          setConfirm(null);
          onSessionChanged?.(parsed, reqSessionId);
          return;
        }
        setConfirm((prev) =>
          prev
            ? {
                ...prev,
                loadingToken: false,
                notice: zhCN.history.clearFailedNotice,
              }
            : null,
        );
      }
    },
    [onSessionChanged],
  );

  const openClearConfirm = useCallback(
    (scope: HistoryClearScope, origin: HTMLElement | null, entryName?: string) => {
      const reqSessionId = activeSessionIdRef.current;
      clearSeqRef.current += 1;
      setConfirm({
        scope,
        entryName,
        token: null,
        affectedCount: null,
        loadingToken: true,
        submitting: false,
        notice: null,
        origin,
      });
      void requestClearToken(scope, reqSessionId, null);
    },
    [requestClearToken],
  );

  const cancelClearConfirm = useCallback(() => {
    tokenSeqRef.current += 1;
    clearSeqRef.current += 1;
    setConfirm(null);
  }, []);

  const submitClearConfirm = useCallback(async () => {
    if (!confirm || !confirm.token || confirm.submitting || confirm.loadingToken) {
      return;
    }
    const reqSessionId = activeSessionIdRef.current;
    const seq = ++clearSeqRef.current;
    const { scope, token } = confirm;
    setConfirm((prev) => (prev ? { ...prev, submitting: true, notice: null } : null));

    try {
      const res = await portRef.current.clear({
        scope,
        token,
        expectedSessionId: reqSessionId,
      });
      if (
        activeSessionIdRef.current !== reqSessionId ||
        clearSeqRef.current !== seq
      ) {
        return;
      }
      setEntries(applyFilter(res.entries, filterRef.current));
      setConfirm(null);
      onPublishFeedback?.(
        scope.kind === "all" ? zhCN.history.clearSuccessAll : zhCN.history.clearSuccessItem,
        "check",
      );
    } catch (err) {
      if (
        activeSessionIdRef.current !== reqSessionId ||
        clearSeqRef.current !== seq
      ) {
        return;
      }
      const parsed = normalizeHistoryError(err);
      if (parsed.code === "session_changed" || parsed.code === "stale_session") {
        setConfirm(null);
        onSessionChanged?.(parsed, reqSessionId);
        return;
      }
      if (parsed.code === "confirmation_invalidated") {
        setConfirm((prev) =>
          prev
            ? {
                ...prev,
                token: null,
                loadingToken: true,
                submitting: false,
                notice: zhCN.history.clearInvalidatedNotice,
              }
            : null,
        );
        void requestClearToken(scope, reqSessionId, zhCN.history.clearInvalidatedNotice);
        return;
      }
      setConfirm((prev) =>
        prev
          ? {
              ...prev,
              submitting: false,
              notice: zhCN.history.clearFailedNotice,
            }
          : null,
      );
    }
  }, [confirm, onPublishFeedback, onSessionChanged, requestClearToken]);

  return {
    entries,
    filter,
    viewMode,
    loadStatus,
    error,
    confirm,
    changeFilter,
    changeViewMode,
    retryLoad,
    openClearConfirm,
    cancelClearConfirm,
    submitClearConfirm,
  };
}

function normalizeHistoryError(err: unknown): HistoryPortError {
  if (err && typeof err === "object" && "code" in err) {
    const obj = err as { code?: unknown; messageKey?: unknown; retry?: unknown };
    return {
      code: typeof obj.code === "string" ? obj.code : "storage_failed",
      messageKey: typeof obj.messageKey === "string" ? obj.messageKey : "history.storage_failed",
      retry: obj.retry === "none" || obj.retry === "manual" ? obj.retry : "manual",
    };
  }
  return { code: "storage_failed", messageKey: "history.storage_failed", retry: "manual" };
}
