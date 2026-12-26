import { useCallback, useEffect, useRef, useState } from "react";
import { useCloudSnapshot, useCloudTarget, type CloudPort, type CloudPrefillGrant, type CloudTaskFilter } from "../../features/cloud-downloads";
import type { OpenSegment } from "./useTransferSegment";

interface UseCloudFeedOptions {
  sessionId: string | undefined;
  accountKey: string | null;
  cloudPort?: CloudPort;
  canListCloud: boolean;
  openSegment: OpenSegment;
  /** ACC-Q01: called once per cloud-download task that turns completed. */
  onCloudCompleted?: () => void;
}

export function useCloudFeed({
  sessionId,
  accountKey,
  cloudPort,
  canListCloud,
  openSegment,
  onCloudCompleted,
}: UseCloudFeedOptions) {
  const [cloudCreateOpen, setCloudCreateOpen] = useState(false);
  const [cloudCreateOrigin, setCloudCreateOrigin] = useState<HTMLElement | null>(null);
  // CLIP-2c / MAG-1c: magnet grants handed to the create dialog from outside
  // it (clipboard bar, `magnet:` protocol). Consumed when the dialog closes.
  const [cloudExternalGrants, setCloudExternalGrants] = useState<CloudPrefillGrant[]>([]);
  const { target: cloudTarget, setTarget: setCloudTarget, verifyTarget: verifyCloudTarget } =
    useCloudTarget(accountKey);
  const [cloudRefreshToken, setCloudRefreshToken] = useState(0);

  const cloudSnapshot = useCloudSnapshot(canListCloud ? cloudPort : undefined, sessionId ?? null);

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
  }, [sessionId]);

  // Closing the dialog consumes the handoff: a later manual open starts clean.
  useEffect(() => {
    if (!cloudCreateOpen) setCloudExternalGrants([]);
  }, [cloudCreateOpen]);

  const openCloudTasks = useCallback((filter: CloudTaskFilter = "active") => openSegment("cloud", filter), [openSegment]);

  // LC-59: the service has read the list again after the submit, so a new task that is
  // in neither list has already ended, and 进行中 would open without it.
  const snapshot = cloudSnapshot.snapshot;
  const openAddedTasks = useCallback((taskIds: (string | null)[]) => {
    const running = snapshot && !snapshot.unavailable
      ? [...snapshot.active, ...snapshot.unresolved].map((task) => task.taskId) : null;
    const allEnded = running !== null && taskIds.length > 0 && taskIds.every((id) => id !== null && !running.includes(id));
    openCloudTasks(allEnded ? "completed" : "active");
  }, [openCloudTasks, snapshot]);

  const openCloudCreate = useCallback((origin: HTMLElement | null) => {
    setCloudCreateOrigin(origin);
    setCloudCreateOpen(true);
  }, []);

  /** CLIP-2c / MAG-1c: show a magnet in the create dialog without submitting it. */
  const appendCloudGrant = useCallback((grant: CloudPrefillGrant) => {
    setCloudExternalGrants((previous) =>
      previous.some((item) => item.grantId === grant.grantId)
        ? previous
        : [...previous, grant],
    );
    setCloudCreateOpen(true);
  }, []);

  return {
    cloudSnapshot,
    cloudCreateOpen,
    setCloudCreateOpen,
    cloudCreateOrigin,
    cloudExternalGrants,
    appendCloudGrant,
    cloudTarget,
    setCloudTarget,
    verifyCloudTarget,
    cloudRefreshToken,
    setCloudRefreshToken,
    tarTasks: cloudSnapshot.snapshot?.tarTasks,
    openCloudTasks,
    openAddedTasks,
    openCloudCreate,
  };
}
