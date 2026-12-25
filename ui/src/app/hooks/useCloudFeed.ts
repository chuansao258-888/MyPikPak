import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { useCloudSnapshot, useCloudTarget, type CloudPort, type CloudPrefillGrant } from "../../features/cloud-downloads";
import type { AppRoute } from "../routes";

interface UseCloudFeedOptions {
  sessionId: string | undefined;
  accountKey: string | null;
  cloudPort?: CloudPort;
  canListCloud: boolean;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  /** ACC-Q01: called once per cloud-download task that turns completed. */
  onCloudCompleted?: () => void;
}

export function useCloudFeed({
  sessionId,
  accountKey,
  cloudPort,
  canListCloud,
  setActivePage,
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
  const [cloudInitialFilter, setCloudInitialFilter] = useState<"active" | "completed" | "failed">("active");
  const [cloudPageEpoch, setCloudPageEpoch] = useState(0);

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
    setCloudInitialFilter("active");
    setCloudPageEpoch(0);
  }, [sessionId]);

  // Closing the dialog consumes the handoff: a later manual open starts clean.
  useEffect(() => {
    if (!cloudCreateOpen) setCloudExternalGrants([]);
  }, [cloudCreateOpen]);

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
    cloudInitialFilter,
    cloudPageEpoch,
    tarTasks: cloudSnapshot.snapshot?.tarTasks,
    openCloudTasks,
    openCloudCreate,
  };
}
