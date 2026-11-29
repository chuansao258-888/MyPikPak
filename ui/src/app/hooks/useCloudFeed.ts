import { useCallback, useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import type { IconName } from "../../components";
import type { TarTaskSnapshot } from "../../domain/cloud";
import { useCloudSnapshot, type CloudPort, type CloudTarget } from "../../features/cloud-downloads";
import { zhCN } from "../../locales/zh-CN";
import type { AppRoute } from "../routes";

const cloudLabels = zhCN.cloud;

interface UseCloudFeedOptions {
  sessionId: string | undefined;
  cloudPort?: CloudPort;
  canListCloud: boolean;
  publishFeedback: (message: string, icon?: IconName, action?: { label: string; onClick: () => void }, onDone?: () => void) => void;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  setContentRevision: Dispatch<SetStateAction<number>>;
  /** ACC-Q01: called once per cloud-download task that turns completed. */
  onCloudCompleted?: () => void;
}

export function useCloudFeed({
  sessionId,
  cloudPort,
  canListCloud,
  publishFeedback,
  setActivePage,
  setContentRevision,
  onCloudCompleted,
}: UseCloudFeedOptions) {
  const [cloudCreateOpen, setCloudCreateOpen] = useState(false);
  const [cloudCreateOrigin, setCloudCreateOrigin] = useState<HTMLElement | null>(null);
  const [cloudTarget, setCloudTarget] = useState<CloudTarget>({ id: null, name: cloudLabels.root });
  const [cloudRefreshToken, setCloudRefreshToken] = useState(0);
  const [cloudInitialFilter, setCloudInitialFilter] = useState<"active" | "completed" | "failed">("active");
  const [cloudPageEpoch, setCloudPageEpoch] = useState(0);

  const cloudSnapshot = useCloudSnapshot(canListCloud ? cloudPort : undefined, sessionId ?? null);
  const [dismissedTarIds, setDismissedTarIds] = useState<Set<string>>(() => new Set());
  const [tarOverrides, setTarOverrides] = useState<Record<string, TarTaskSnapshot>>({});
  const completedTarIds = useRef<Set<string>>(new Set());

  // ACC-Q01: the snapshot only counts completed tasks, so a rising completedCount
  // is the completion edge. The first observation only baselines the count.
  const cloudCompletedCountRef = useRef<number | null>(null);
  const cloudCompletedCount = cloudSnapshot.snapshot?.completedCount ?? null;
  useEffect(() => {
    cloudCompletedCountRef.current = null;
  }, [sessionId]);
  useEffect(() => {
    if (cloudCompletedCount === null) return;
    const previous = cloudCompletedCountRef.current;
    cloudCompletedCountRef.current = cloudCompletedCount;
    if (previous !== null && cloudCompletedCount > previous) onCloudCompleted?.();
  }, [cloudCompletedCount, onCloudCompleted]);

  useEffect(() => {
    setCloudCreateOpen(false);
    setCloudTarget({ id: null, name: cloudLabels.root });
    setCloudInitialFilter("active");
    setCloudPageEpoch(0);
  }, [sessionId]);

  const mergedTarTasks = useMemo(
    () => (cloudSnapshot.snapshot?.tarTasks ?? []).map((task) => {
      const override = tarOverrides[task.operationId];
      return override && override.operationId === task.operationId ? override : task;
    }),
    [cloudSnapshot.snapshot?.tarTasks, tarOverrides],
  );

  useEffect(() => {
    if (!sessionId) return;
    for (const task of mergedTarTasks) {
      if (task.state !== "confirmed" || completedTarIds.current.has(task.operationId)) continue;
      completedTarIds.current.add(task.operationId);
      const dismiss = () => setDismissedTarIds((previous) => new Set(previous).add(task.operationId));
      publishFeedback(zhCN.files.tarCompleted, "check", {
        label: zhCN.files.viewAction,
        onClick: () => {
          dismiss();
          setContentRevision((value) => value + 1);
        },
      }, dismiss);
    }
  }, [mergedTarTasks, publishFeedback, sessionId, setContentRevision]);

  useEffect(() => {
    completedTarIds.current = new Set();
    setDismissedTarIds(new Set());
    setTarOverrides({});
  }, [sessionId]);

  const openCloudTasks = useCallback((filter: "active" | "completed" | "failed" = "active") => {
    if (!cloudPort || !canListCloud) return false;
    setCloudInitialFilter(filter);
    setCloudPageEpoch((n) => n + 1);
    setActivePage("cloud");
    return true;
  }, [canListCloud, cloudPort, setActivePage]);

  const openCloudCreate = useCallback((origin: HTMLElement | null) => {
    setCloudCreateOrigin(origin);
    setCloudCreateOpen(true);
  }, []);

  const visibleTarTasks = useMemo(
    () => mergedTarTasks.filter((task) => !dismissedTarIds.has(task.operationId)),
    [dismissedTarIds, mergedTarTasks],
  );

  return {
    cloudSnapshot,
    cloudCreateOpen,
    setCloudCreateOpen,
    cloudCreateOrigin,
    cloudTarget,
    setCloudTarget,
    cloudRefreshToken,
    setCloudRefreshToken,
    cloudInitialFilter,
    cloudPageEpoch,
    mergedTarTasks,
    visibleTarTasks,
    openCloudTasks,
    openCloudCreate,
    setTarOverrides,
    setDismissedTarIds,
  };
}
