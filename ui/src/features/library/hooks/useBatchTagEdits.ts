import { useEffect, useRef, useState } from "react";
import { newRequestId } from "../../../domain/id";
import { foldLibraryName, type LibraryPort } from "../../../domain/library";
import { isOutcomeUnknownError, isTimeoutError, parsePortError } from "../../../domain/portError";
import type { StepAsideNotice } from "../../../components/feedback/useStepAsideNotice";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";

const text = zhCN.library.metadata;

export interface BatchTagWork {
  folderId: string;
  name: string;
}

export type CoverageMap = Map<number, { name: string; folders: Set<string> }>;

type QueuedTagEdit =
  | { id: string; kind: "add"; name: string; tempId: number; inFlight?: boolean; removed?: boolean }
  | { id: string; kind: "remove"; entityId: number; name: string; inFlight?: boolean };

interface BatchTagSession {
  sessionId: string;
  folderIds: string[];
  confirmed: CoverageMap;
  queue: QueuedTagEdit[];
  processing: boolean;
  isOpen: boolean;
}

function applyQueuedEdits(
  base: CoverageMap,
  queue: readonly QueuedTagEdit[],
  folderIds: readonly string[],
): CoverageMap {
  const next: CoverageMap = new Map();
  for (const [id, entry] of base.entries()) {
    next.set(id, { name: entry.name, folders: new Set(entry.folders) });
  }
  for (const edit of queue) {
    if (edit.kind === "add") {
      // FT-2: an add that was already removed with × is hidden immediately.
      if (edit.removed) continue;
      next.set(edit.tempId, { name: edit.name, folders: new Set(folderIds) });
    } else {
      next.delete(edit.entityId);
    }
  }
  return next;
}

// reuse-ignore: per-opening edit session hook wrapping LibraryPort, not duplicating it
export function useBatchTagEdits({
  open,
  works,
  port,
  sessionId,
  tagOptions,
  notices,
  onSaved,
}: {
  open: boolean;
  works: BatchTagWork[];
  port: Pick<LibraryPort, "workDetails" | "tagsEdit">;
  sessionId: string;
  tagOptions: Array<{ entityId: number; name: string }>;
  notices: StepAsideNotice;
  onSaved: () => void;
}) {
  const [coverage, setCoverage] = useState<CoverageMap>(new Map());
  const [error, setError] = useState("");
  const openSessionRef = useRef<BatchTagSession | null>(null);
  const tempIdSeqRef = useRef(0);
  const noticesRef = useRef(notices);
  noticesRef.current = notices;
  const onSavedRef = useRef(onSaved);
  onSavedRef.current = onSaved;
  const portRef = useRef(port);
  portRef.current = port;

  // The list behind the dialog reads itself again after each edit: the same works are the same opening.
  const worksRef = useRef(works);
  worksRef.current = works;
  const worksKey = works.map((work) => work.folderId).join("\n");

  const refreshView = (session: BatchTagSession) => {
    if (openSessionRef.current !== session || !session.isOpen) return;
    setCoverage(applyQueuedEdits(session.confirmed, session.queue, session.folderIds));
  };

  useEffect(() => {
    if (!open || !worksKey) {
      if (openSessionRef.current) {
        openSessionRef.current.isOpen = false;
        openSessionRef.current = null;
      }
      return;
    }
    const session: BatchTagSession = {
      sessionId,
      folderIds: worksRef.current.map((work) => work.folderId),
      confirmed: new Map(),
      queue: [],
      processing: false,
      isOpen: true,
    };
    openSessionRef.current = session;
    setCoverage(new Map());
    setError("");
    void portRef.current
      .workDetails({ expectedSessionId: sessionId, folderIds: session.folderIds })
      .then((details) => {
        if (!noticesRef.current.isCurrentSession(session.sessionId)) return;
        const next: CoverageMap = new Map();
        for (const detail of details) {
          for (const tag of detail.tags) {
            const entry = next.get(tag.entityId) ?? { name: tag.name, folders: new Set<string>() };
            entry.folders.add(detail.folderId);
            next.set(tag.entityId, entry);
          }
        }
        session.confirmed = next;
        refreshView(session);
      })
      .catch(() => {
        if (openSessionRef.current === session && session.isOpen) {
          setError(zhCN.library.entities.loadFailed);
        }
      });
    return () => {
      session.isOpen = false;
      if (openSessionRef.current === session) {
        openSessionRef.current = null;
      }
    };
  }, [open, sessionId, worksKey]);

  const drainQueue = async (session: BatchTagSession) => {
    if (session.processing) return;
    session.processing = true;
    try {
      while (session.queue.length > 0) {
        const item = session.queue[0]!;
        if (!noticesRef.current.isCurrentSession(session.sessionId)) return;
        // Never send a negative/made-up entityId.
        if (item.kind === "remove" && item.entityId <= 0) {
          session.queue.shift();
          refreshView(session);
          continue;
        }
        item.inFlight = true;
        try {
          const result = await portRef.current.tagsEdit({
            expectedSessionId: session.sessionId,
            requestId: newRequestId(),
            folderIds: session.folderIds,
            add: item.kind === "add" ? [item.name] : [],
            remove: item.kind === "remove" ? [item.entityId] : [],
          });
          if (!noticesRef.current.isCurrentSession(session.sessionId)) return;
          const nextConfirmed: CoverageMap = new Map();
          for (const tag of result.tags) {
            nextConfirmed.set(tag.entityId, {
              name: tag.name,
              folders: new Set(session.folderIds.slice(0, tag.workCount)),
            });
          }
          session.confirmed = nextConfirmed;
          session.queue.shift();
          // FT-2: if this add was removed with × while in flight, enqueue its real removal
          // unless a later add for the same tag name is still queued and active.
          if (item.kind === "add" && item.removed) {
            const folded = foldLibraryName(item.name);
            const readded = session.queue.some(
              (edit) => edit.kind === "add" && !edit.removed && foldLibraryName(edit.name) === folded,
            );
            if (!readded) {
              const created = result.tags.find((t) => foldLibraryName(t.name) === folded);
              if (created) {
                session.queue.push({
                  id: `rm-${created.entityId}-${++tempIdSeqRef.current}`,
                  kind: "remove",
                  entityId: created.entityId,
                  name: created.name,
                });
              }
            }
          }
          refreshView(session);
          onSavedRef.current();
        } catch (raw) {
          if (!noticesRef.current.isCurrentSession(session.sessionId)) return;
          session.queue.shift();
          // FT-2: if the user already pressed × on this in-flight add, stay silent.
          if (item.kind === "add" && item.removed) {
            refreshView(session);
            continue;
          }
          const parsed = parsePortError(raw, { code: "ipc_failed", messageKey: "ipc.failed" });
          const reason = resolveMessage(parsed.messageKey, text.saveFailed);
          const unknown = isOutcomeUnknownError(parsed) || isTimeoutError(parsed);
          if (openSessionRef.current === session && session.isOpen) {
            setError(reason);
          } else {
            noticesRef.current.attention({
              replaceKey: `batch-tag:${session.folderIds.join(",")}:${item.name}`,
              message: unknown
                ? text.batchUpdateUnknownNotice(item.name, reason)
                : text.batchUpdateFailedNotice(item.name, reason),
              kind: unknown ? "partial" : "error",
              tone: unknown ? "warning" : "error",
            });
          }
          refreshView(session);
        }
      }
    } finally {
      session.processing = false;
    }
  };

  const add = (rawName: string) => {
    const session = openSessionRef.current;
    const name = rawName.trim();
    if (!session || !name) return;
    setError("");
    const folded = foldLibraryName(name);
    const existing = tagOptions.find((tag) => foldLibraryName(tag.name) === folded);
    const tempId = existing?.entityId ?? -(++tempIdSeqRef.current);
    session.queue.push({
      id: `add-${Date.now()}-${++tempIdSeqRef.current}`,
      kind: "add",
      name,
      tempId,
    });
    refreshView(session);
    void drainQueue(session);
  };

  const remove = (entityId: number) => {
    const session = openSessionRef.current;
    if (!session) return;
    setError("");
    if (entityId < 0) {
      const queuedIdx = session.queue.findIndex(
        (q) => q.kind === "add" && !q.removed && q.tempId === entityId,
      );
      if (queuedIdx >= 0) {
        const target = session.queue[queuedIdx]!;
        if (!target.inFlight) {
          session.queue.splice(queuedIdx, 1);
        } else if (target.kind === "add") {
          target.removed = true;
        }
        refreshView(session);
      }
      return;
    }
    const existingName =
      coverage.get(entityId)?.name ??
      session.confirmed.get(entityId)?.name ??
      tagOptions.find((t) => t.entityId === entityId)?.name ??
      String(entityId);
    session.queue.push({
      id: `rm-${entityId}-${++tempIdSeqRef.current}`,
      kind: "remove",
      entityId,
      name: existingName,
    });
    refreshView(session);
    void drainQueue(session);
  };

  return { coverage, error, add, remove };
}
