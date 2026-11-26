import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, RefObject, SetStateAction } from "react";
import { zhCN } from "../../../locales/zh-CN";
import type { ArchiveEntry, ArchivePort, ArchivePortError } from "../state/types";

const labels = zhCN.archive;

export type PageStatus = "loading" | "ready" | "error" | "locked";
export type AppendStatus = "idle" | "loading" | "error" | "exhausted" | "stopped";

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
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [status, setStatus] = useState<PageStatus>("loading");
  const [append, setAppend] = useState<AppendStatus>("idle");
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
  const epoch = useRef(0);
  const inFlight = useRef(false);
  const seenCursors = useRef(new Set<string>());

  useEffect(() => {
    const scope = ++epoch.current;
    setStatus("loading");
    setError(null);
    setEntries([]);
    setNextCursor(null);
    setAppend("idle");
    seenCursors.current = new Set();
    selectedTouched.current = false;
    port.listEntries({
      expectedSessionId: sessionId,
      archiveFileId,
      innerPath,
      password,
      cursor: null,
    }).then(
      (page) => {
        if (epoch.current !== scope) return;
        setMeta({ name: page.archiveName, encrypted: page.encrypted, usesDefaultDestination: page.usesDefaultDestination });
        const safe = page.entries.filter((entry) => isSafeArchivePath(entry.path));
        if (safe.length !== page.entries.length) {
          setNotice({ tone: "warning", message: labels.hostileIgnored });
        }
        setEntries(safe);
        setSelected(new Set(safe.map((entry) => entry.path)));
        setNextCursor(page.nextCursor);
        setAppend(page.nextCursor === null ? "exhausted" : "idle");
        setStatus("ready");
        setUnlocking(false);
      },
      (raw: unknown) => {
        if (epoch.current !== scope) return;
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
    );
  }, [port, sessionId, archiveFileId, innerPath, password, unlockEpoch, handleFailure]);

  const loadMore = useCallback(async () => {
    if (inFlight.current || nextCursor === null) return;
    const cursor = nextCursor;
    if (seenCursors.current.has(cursor)) {
      setNextCursor(null);
      setAppend("stopped");
      return;
    }
    inFlight.current = true;
    setAppend("loading");
    const scope = epoch.current;
    try {
      const page = await port.listEntries({
        expectedSessionId: sessionId,
        archiveFileId,
        innerPath,
        password,
        cursor,
      });
      if (epoch.current !== scope) return;
      seenCursors.current.add(cursor);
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
      if (page.nextCursor !== null && seenCursors.current.has(page.nextCursor)) {
        setNextCursor(null);
        setAppend("stopped");
      } else {
        setNextCursor(page.nextCursor);
        setAppend(page.nextCursor === null ? "exhausted" : "idle");
      }
    } catch (raw) {
      if (epoch.current !== scope) return;
      handleFailure(raw);
      setAppend("error");
    } finally {
      if (epoch.current === scope) inFlight.current = false;
    }
  }, [port, sessionId, archiveFileId, innerPath, password, nextCursor, handleFailure]);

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
    append,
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
