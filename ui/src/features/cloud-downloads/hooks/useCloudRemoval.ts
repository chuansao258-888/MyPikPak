import { useCallback, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { CloudPort, CloudPortError, CloudTask } from "../state/types";
import { isCloudTaskActive } from "../state/types";

const labels = zhCN.cloud;

interface CloudNotice {
  tone: "info" | "warning" | "error";
  message: string;
}

export interface CloudRemovalConfirm {
  tasks: CloudTask[];
  origin: HTMLElement | null;
}

export interface UseCloudRemovalArgs {
  sessionId: string;
  port: CloudPort;
  canRemove: boolean;
  setTasks: Dispatch<SetStateAction<CloudTask[]>>;
  setNotice: Dispatch<SetStateAction<CloudNotice | null>>;
  handleFailure: (raw: unknown) => CloudPortError;
  loadFirst: (silent?: boolean) => Promise<void>;
  publishSuccess: (message: string) => void;
  onFailed: (ids: readonly string[]) => void;
}

export interface CloudRemovalController {
  removing: ReadonlySet<string>;
  confirm: CloudRemovalConfirm | null;
  busy: boolean;
  isRemovable: (task: CloudTask) => boolean;
  remove: (tasks: readonly CloudTask[], origin?: HTMLElement | null) => void;
  confirmRemoval: () => void;
  closeConfirm: () => void;
}

// reuse-ignore: removes the records one by one and rolls back; BatchResultNotice only shows a result.
export function useCloudRemoval({
  sessionId,
  port,
  canRemove,
  setTasks,
  setNotice,
  handleFailure,
  loadFirst,
  publishSuccess,
  onFailed,
}: UseCloudRemovalArgs): CloudRemovalController {
  const [removing, setRemovingState] = useState<ReadonlySet<string>>(() => new Set());
  const removingRef = useRef<ReadonlySet<string>>(removing);
  const [confirm, setConfirmState] = useState<CloudRemovalConfirm | null>(null);
  const confirmRef = useRef<CloudRemovalConfirm | null>(null);
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);

  const setRemoving = useCallback((next: ReadonlySet<string>) => {
    removingRef.current = next;
    setRemovingState(next);
  }, []);

  const addRemoving = useCallback((ids: readonly string[]) => {
    const next = new Set(removingRef.current);
    for (const id of ids) next.add(id);
    setRemoving(next);
  }, [setRemoving]);

  const dropRemoving = useCallback((ids: readonly string[]) => {
    const dropped = new Set(ids);
    const next = new Set([...removingRef.current].filter((id) => !dropped.has(id)));
    if (next.size !== removingRef.current.size) setRemoving(next);
  }, [setRemoving]);

  const isRemovable = useCallback(
    (task: CloudTask) => canRemove && !isCloudTaskActive(task.state),
    [canRemove],
  );

  const closeConfirm = useCallback(() => {
    confirmRef.current = null;
    setConfirmState(null);
  }, []);

  const remove = useCallback((tasks: readonly CloudTask[], origin: HTMLElement | null = null) => {
    if (busyRef.current) return;
    const seen = new Set<string>();
    const eligible = tasks.filter((task) => {
      if (!isRemovable(task) || seen.has(task.taskId)) return false;
      seen.add(task.taskId);
      return true;
    });
    if (eligible.length === 0) return;
    const next = { tasks: eligible, origin };
    confirmRef.current = next;
    setConfirmState(next);
  }, [isRemovable]);

  const runRemoval = useCallback(async (targets: readonly CloudTask[]) => {
    const ids = targets.map((task) => task.taskId);
    addRemoving(ids);
    const failures: CloudPortError[] = [];
    let removed = false;
    let alreadyGone = false;

    try {
      for (const task of targets) {
        try {
          const answer = await port.removeTask({ expectedSessionId: sessionId, taskId: task.taskId });
          setTasks((previous) => previous.filter((item) => item.taskId !== task.taskId));
          if (answer) removed = true;
          else alreadyGone = true;
        } catch (raw) {
          const failure = handleFailure(raw);
          failures.push(failure);
          setTasks((previous) => previous.some((item) => item.taskId === task.taskId) ? previous : [...previous, task]);
          dropRemoving([task.taskId]);
          onFailed([task.taskId]);
          if (isSessionChangedError(failure)) break;
        }
      }

      if (removed) publishSuccess(labels.removedToast);
      else if (failures.length === 0 && alreadyGone) {
        setNotice({ tone: "info", message: labels.removedAlready });
      }
      if (failures.length > 0) {
        const first = failures[0];
        setNotice({
          tone: "error",
          message: failures.length === 1 && first
            ? resolveMessage(first.messageKey)
            : labels.removeManyFailed(failures.length),
        });
      }

      await loadFirst(true);
    } finally {
      // Failed rows already left; the rest stay hidden through the reload that follows.
      dropRemoving(ids);
      busyRef.current = false;
      setBusy(false);
    }
  }, [addRemoving, dropRemoving, handleFailure, loadFirst, onFailed, port, publishSuccess, sessionId, setNotice, setTasks]);

  const confirmRemoval = useCallback(() => {
    const current = confirmRef.current;
    if (!current || busyRef.current) return;
    confirmRef.current = null;
    setConfirmState(null);
    busyRef.current = true;
    setBusy(true);
    void runRemoval(current.tasks);
  }, [runRemoval]);

  return {
    removing,
    confirm,
    busy,
    isRemovable,
    remove,
    confirmRemoval,
    closeConfirm,
  };
}
