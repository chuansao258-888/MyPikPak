import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, RefObject, SetStateAction } from "react";
import { useCursorPagination, type CursorAppendStatus } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ArchiveEntry, ArchivePort, ArchivePortError } from "../state/types";

const labels = zhCN.archive;

export type PageStatus = "loading" | "ready" | "error" | "locked";
export type AppendStatus = CursorAppendStatus;

function isSafeArchivePath(path: string): boolean {
  if (path.startsWith("/") || path.includes("..") || path.includes("\\") || path.includes(":")) {
    return false;
  }
  return path.split("/").every((segment) => segment.length > 0 && segment !== ".");
}

export function useArchiveBrowser({
  port,
  sessionId,
  archiveFileId,
  archiveName,
  handleFailure,
  setNotice,
  extractOperation,
}: {
  port: ArchivePort;
  sessionId: string;
  archiveFileId: string;
  archiveName: string;
  handleFailure: (raw: unknown) => ArchivePortError;
  setNotice: Dispatch<SetStateAction<{ tone: "info" | "warning" | "error"; message: string } | null>>;
  extractOperation: RefObject<string | null>;
}) {
  const [innerPath, setInnerPath] = useState<string | null>(null);
  const [entries, setEntries] = useState<ArchiveEntry[]>([]);
  const [status, setStatus] = useState<PageStatus>("loading");
  const [error, setError] = useState<ArchivePortError | null>(null);
  const [meta, setMeta] = useState({ name: archiveName, encrypted: false, usesDefaultDestination: false });
  const [password, setPassword] = useState<string | null>(null);
  const [unlockEpoch, setUnlockEpoch] = useState(0);
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [passwordInput, setPasswordInput] = useState("");
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [unlocking, setUnlocking] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const selectedTouched = useRef(false);
  const scopeKey = JSON.stringify([sessionId, archiveFileId, innerPath, password, unlockEpoch]);
  const {
    nextCursor,
    appendStatus,
    runFirst,
    loadMore: loadMorePage,
    invalidate,
  } = useCursorPagination({ scopeKey });

  useEffect(() => () => invalidate(), [invalidate]);

  useEffect(() => {
    setStatus("loading");
    setError(null);
    setEntries([]);
    selectedTouched.current = false;
    void runFirst(
      () => port.listEntries({
        expectedSessionId: sessionId,
        archiveFileId,
        innerPath,
        password,
        cursor: null,
      }),
      {
        onPage: (page) => {
          setMeta({ name: page.archiveName, encrypted: page.encrypted, usesDefaultDestination: page.usesDefaultDestination });
          const safe = page.entries.filter((entry) => isSafeArchivePath(entry.path));
          if (safe.length !== page.entries.length) {
            setNotice({ tone: "warning", message: labels.hostileIgnored });
          }
          setEntries(safe);
          setSelected(new Set(safe.map((entry) => entry.path)));
          setStatus("ready");
          setUnlocking(false);
        },
        onError: (raw: unknown) => {
          const failure = handleFailure(raw);
          setUnlocking(false);
          if (failure.code === "archive_password_required") {
            setPasswordError(null);
            setPasswordOpen(true);
            setStatus("locked");
            return;
          }
          if (failure.code === "archive_password_incorrect") {
            setPasswordError(labels.passwordIncorrect);
            setPasswordOpen(true);
            setStatus("locked");
            return;
          }
          setError(failure);
          setStatus("error");
        },
      },
    );
  }, [port, sessionId, archiveFileId, innerPath, password, unlockEpoch, handleFailure, runFirst]);

  const loadMore = useCallback(async () => {
    await loadMorePage(
      (cursor) => port.listEntries({
        expectedSessionId: sessionId,
        archiveFileId,
        innerPath,
        password,
        cursor,
      }),
      {
        onPage: (page) => {
          const safe = page.entries.filter((entry) => isSafeArchivePath(entry.path));
          if (safe.length !== page.entries.length) {
            setNotice((prev) => prev ?? { tone: "warning", message: labels.hostileIgnored });
          }
          setEntries((prev) => {
            const known = new Set(prev.map((entry) => entry.path));
            return [...prev, ...safe.filter((entry) => !known.has(entry.path))];
          });
          if (!selectedTouched.current) {
            setSelected((prev) => new Set([...prev, ...safe.map((entry) => entry.path)]));
          }
        },
        onError: (raw) => {
          handleFailure(raw);
        },
      },
    );
  }, [port, sessionId, archiveFileId, innerPath, password, handleFailure, loadMorePage, setNotice]);

  const segments = innerPath === null ? [] : innerPath.split("/").filter(Boolean);
  const allLoadedSelected = entries.length > 0 && entries.every((entry) => selected.has(entry.path));

  const toggleEntry = (path: string) => {
    selectedTouched.current = true;
    extractOperation.current = null;
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const toggleAll = () => {
    selectedTouched.current = true;
    extractOperation.current = null;
    setSelected(allLoadedSelected ? new Set() : new Set(entries.map((entry) => entry.path)));
  };

  const openWithPassword = () => {
    setPasswordInput("");
    setPasswordError(null);
    setPasswordOpen(true);
  };

  const submitPassword = () => {
    if (passwordInput.length === 0) return;
    setUnlocking(true);
    setPassword(passwordInput);
    setPasswordInput("");
    setPasswordOpen(false);
    setPasswordError(null);
    setUnlockEpoch((value) => value + 1);
    setNotice(null);
  };

  return {
    innerPath,
    entries,
    nextCursor,
    status,
    append: appendStatus,
    error,
    meta,
    password,
    selected,
    segments,
    allLoadedSelected,
    passwordOpen,
    passwordInput,
    passwordError,
    unlocking,
    setInnerPath,
    setPassword,
    setUnlockEpoch,
    setPasswordOpen,
    setPasswordInput,
    setPasswordError,
    loadMore,
    toggleEntry,
    toggleAll,
    openWithPassword,
    submitPassword,
  };
}
