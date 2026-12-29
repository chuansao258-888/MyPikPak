import { useCallback, useEffect, useRef, useState } from "react";
import { isMissingEntryError } from "../../../domain/portError";
import { zhCN } from "../../../locales/zh-CN";
import type { NamesTakenLookup, NamesTakenResult } from "../../../domain/namesTaken";
import { validateEntryName } from "../names";
import type { DrivePort } from "../state/types";

const DEBOUNCE_MS = 150;

type NameEntryKind = "file" | "folder";

export interface UseNameCheckOptions {
  open: boolean;
  sessionId: string;
  mode: "create" | "rename";
  entryId?: string;
  entryKind: NameEntryKind;
  initialValue: string;
  initialDraft?: string;
  initialError?: string | null;
  initialSuggestion?: string | null;
  initialBlocked?: boolean;
  parentId: string | null;
  drivePort: DrivePort;
  namesTaken?: NamesTakenLookup;
}

interface NameCheckState {
  name: string | null;
  error: string | null;
  suggestion: string | null;
  blocked: boolean;
}

const EMPTY: NameCheckState = { name: null, error: null, suggestion: null, blocked: false };

function takenText(kind: NameEntryKind): string {
  return kind === "folder" ? zhCN.files.nameTakenFolder : zhCN.files.nameTakenFile;
}

/** NAM-2..4: debounced exact-name lookup for the name card, with one getEntry confirm per hit. */
// reuse-ignore: name lookup state for a card; FolderPickerDialog is a dialog component (token overlap only)
export function useNameCheck({
  open,
  sessionId,
  mode,
  entryId,
  entryKind,
  initialValue,
  initialDraft,
  initialError = null,
  initialSuggestion = null,
  initialBlocked = false,
  parentId,
  drivePort,
  namesTaken,
}: UseNameCheckOptions) {
  const [check, setCheck] = useState<NameCheckState>(EMPTY);
  const aliveRef = useRef(true);
  const openRef = useRef(open);
  openRef.current = open;
  const sessionRef = useRef(sessionId);
  sessionRef.current = sessionId;
  const seqRef = useRef(0);
  const nameRef = useRef<string | null>(null);
  const timerRef = useRef<number | null>(null);
  const lastLookupRef = useRef<{ name: string; suggestedName: string | null } | null>(null);

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const isLive = useCallback((seq: number, name: string, session: string) => (
    aliveRef.current
    && openRef.current
    && seqRef.current === seq
    && nameRef.current === name
    && sessionRef.current === session
  ), []);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      seqRef.current += 1;
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    seqRef.current += 1;
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    if (open && (initialError || initialSuggestion)) {
      const seededName = (initialDraft ?? initialValue).trim();
      nameRef.current = seededName;
      lastLookupRef.current = initialSuggestion ? { name: seededName, suggestedName: initialSuggestion } : null;
      setCheck({
        name: seededName,
        error: initialError,
        suggestion: initialSuggestion,
        blocked: initialBlocked,
      });
      return;
    }
    nameRef.current = null;
    lastLookupRef.current = null;
    setCheck(EMPTY);
  }, [open, sessionId, mode, entryId, entryKind, initialValue, initialDraft, initialError, initialSuggestion, initialBlocked, parentId]);

  const runLookup = useCallback(async (name: string, seq: number) => {
    if (!namesTaken) return;
    const session = sessionId;
    const kind = entryKind;
    const text = takenText(kind);
    let result: NamesTakenResult;
    try {
      result = await namesTaken({
        expectedSessionId: session,
        parentId: mode === "create" ? parentId : null,
        renameEntryId: mode === "rename" ? entryId ?? null : null,
        items: [{ name, kind }],
      });
    } catch {
      if (isLive(seq, name, session)) setCheck(EMPTY);
      return;
    }
    if (!isLive(seq, name, session)) return;
    const item = result.items[0];
    const suggestedName = item?.suggestedName ?? null;
    lastLookupRef.current = { name, suggestedName };
    if (!item?.taken) {
      setCheck(EMPTY);
      return;
    }
    const takenBy = item.takenBy;
    const checkedParentId = result.parentId;
    setCheck({ name, error: text, suggestion: suggestedName, blocked: true });
    if (!drivePort.getEntry || !takenBy) {
      setCheck({ name, error: text, suggestion: suggestedName, blocked: false });
      return;
    }
    try {
      const detail = await drivePort.getEntry({ entryId: takenBy, expectedSessionId: session });
      if (!isLive(seq, name, session)) return;
      const folderId = detail.locationPath.length > 0 ? detail.locationPath.at(-1)!.id : undefined;
      const same = detail.name === name && detail.kind === kind && folderId === checkedParentId;
      setCheck(same ? { name, error: text, suggestion: suggestedName, blocked: true } : EMPTY);
    } catch (error) {
      if (!isLive(seq, name, session)) return;
      setCheck(isMissingEntryError(error) ? EMPTY : { name, error: text, suggestion: suggestedName, blocked: false });
    }
  }, [drivePort, entryId, entryKind, isLive, mode, namesTaken, parentId, sessionId]);

  const reportDraft = useCallback((raw: string) => {
    const name = raw.trim();
    nameRef.current = name;
    const seq = ++seqRef.current;
    clearTimer();
    lastLookupRef.current = null;
    setCheck(EMPTY);
    if (!open || !namesTaken) return;
    if (name.length === 0 || validateEntryName(name) !== null) return;
    if (mode === "rename" && name === initialValue.trim()) return;
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null;
      void runLookup(name, seq);
    }, DEBOUNCE_MS);
  }, [clearTimer, initialValue, mode, namesTaken, open, runLookup]);

  const setServerConflict = useCallback((rawName: string, fallbackSuggestion: string | null) => {
    const name = rawName.trim();
    if (nameRef.current !== null && nameRef.current !== name) return;
    seqRef.current += 1;
    clearTimer();
    nameRef.current = name;
    const lookup = lastLookupRef.current;
    const suggestion = lookup && lookup.name === name && lookup.suggestedName
      ? lookup.suggestedName
      : fallbackSuggestion;
    setCheck({ name, error: takenText(entryKind), suggestion, blocked: true });
  }, [clearTimer, entryKind]);

  return {
    error: check.error,
    suggestion: check.suggestion,
    blocked: check.blocked,
    reportDraft,
    setServerConflict,
  };
}
