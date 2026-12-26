import { useCallback, useEffect, useRef, type MutableRefObject } from "react";
import { countsAsTransfer, type TransferPort, type UploadFolderJobsPort } from "../../features/transfers";

export type LocalTransferCountResult =
  | { kind: "ok"; count: number }
  | { kind: "timeout" | "error" | "late" };

interface UseLocalTransferCountOptions {
  activeSessionIdRef: MutableRefObject<string | null>;
  queue: TransferPort | undefined;
  sessionId: string | undefined;
  folderJobsPort?: UploadFolderJobsPort;
}

export function useLocalTransferCount({
  activeSessionIdRef,
  queue,
  sessionId,
  folderJobsPort,
}: UseLocalTransferCountOptions) {
  const readEpochRef = useRef(0);

  useEffect(() => {
    readEpochRef.current += 1;
  }, [sessionId]);

  const readLocalTransferCount = useCallback((): Promise<LocalTransferCountResult> => {
    const expected = activeSessionIdRef.current;
    const getSnapshot = queue?.getSnapshot;
    if (!expected || !getSnapshot) return Promise.resolve({ kind: "ok", count: 0 });
    const epoch = ++readEpochRef.current;
    return new Promise((resolve) => {
      let settled = false;
      const timer = window.setTimeout(() => {
        if (settled) return;
        settled = true;
        // An expired older request must not invalidate a newer session/read.
        if (readEpochRef.current === epoch) readEpochRef.current += 1;
        resolve({ kind: "timeout" });
      }, 1000);
      // LC-70: a folder job is one transfer; its files are not in the snapshot.
      Promise.all([
        getSnapshot({ expectedSessionId: expected }),
        folderJobsPort?.getUploadFolders({ expectedSessionId: expected }),
      ]).then(([snapshot, folders]) => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timer);
        if (epoch !== readEpochRef.current || activeSessionIdRef.current !== expected
          || snapshot.sessionId !== expected) {
          resolve({ kind: "late" });
          return;
        }
        resolve({
          kind: "ok",
          count: snapshot.tasks.filter((task) =>
            task.state === "queued" || task.state === "running" || task.state === "pausing").length
            + (folders?.jobs.filter(countsAsTransfer).length ?? 0),
        });
      }, () => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timer);
        resolve(epoch === readEpochRef.current ? { kind: "error" } : { kind: "late" });
      });
    });
  }, [activeSessionIdRef, folderJobsPort, queue]);

  return { readLocalTransferCount };
}
