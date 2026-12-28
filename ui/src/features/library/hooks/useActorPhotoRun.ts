import { useCallback, useEffect, useRef, useState } from "react";
import { newRequestId } from "../../../domain/id";
import type { LibraryActorPhotoChange, LibraryActorPhotoProgress, LibraryPort } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import { ACTOR_PHOTO_REPEAT_MS } from "./useActorPhotos";

/** Lifetime of an end text and of an error: same place as the button, six seconds. */
export const ACTOR_PHOTO_NOTICE_MS = 6000;
/** 获取头像 is offered again this long after 停止 when the host sends no last event. */
export const ACTOR_PHOTO_STOP_MS = 2000;

export type ActorPhotoNotice =
  | { kind: "found"; found: number; none: number; later: number }
  | { kind: "closed"; later: number }
  | { kind: "failed" };

export function actorPhotoNoticeFor(event: LibraryActorPhotoProgress): ActorPhotoNotice {
  if (event.state === "failed") return { kind: "failed" };
  const none = Math.max(0, event.total - event.found - event.later);
  return event.javdbClosed && event.later > 0
    ? { kind: "closed", later: event.later }
    : { kind: "found", found: event.found, none, later: event.later };
}

export function actorPhotoNoticeText(notice: ActorPhotoNotice): string {
  const text = zhCN.library.actorPhotos;
  return notice.kind === "failed" ? text.failed
    : notice.kind === "closed" ? text.javdbClosed(notice.later)
      : text.found(notice.found, notice.none, notice.later);
}

export interface ActorPhotoRun {
  running: boolean;
  /** 停止 was pressed and the host has not ended the job yet: neither the progress nor the button. */
  stopping: boolean;
  done: number;
  total: number;
  notice: ActorPhotoNotice | null;
  error: string;
  start: () => void;
  stop: () => void;
}

interface Options {
  port: Pick<LibraryPort, "actorPhotosStart" | "actorPhotosCancel" | "onActorPhotosProgress" | "entitiesPage">;
  sessionId: string;
  inView?: boolean;
  onPublishFeedback?: (message: string, icon?: "check" | "alert") => void;
  missingPhotos: number | null;
  onChanged: (changes: readonly LibraryActorPhotoChange[]) => void;
  /** null while the host has not answered how many actors are still missing. */
  onMissingChange: (missing: number | null) => void;
}

/** One press of 获取头像. It lives until the host has ended the job, also after 停止. */
interface Run {
  jobId: string | null;
  /** Events that came before the answer of the start named the job. */
  early: LibraryActorPhotoProgress[];
  stopping: boolean;
  ended: boolean;
}

type Phase = "idle" | "running" | "stopping";

// reuse-ignore: hook that runs the job; LibraryActorPhotoProgress is the event type it reads
export function useActorPhotoRun({ port, sessionId, missingPhotos, onChanged, onMissingChange, inView = true, onPublishFeedback }: Options): ActorPhotoRun {
  const [phase, setPhase] = useState<Phase>("idle");
  const [progress, setProgress] = useState({ done: 0, total: 0 });
  const [notice, setNotice] = useState<ActorPhotoNotice | null>(null);
  const [error, setError] = useState("");
  const latest = useRef({ missingPhotos, onChanged, onMissingChange, inView, onPublishFeedback });
  latest.current = { missingPhotos, onChanged, onMissingChange, inView, onPublishFeedback };
  /** The count of the last answer; it stands in when the host cannot be asked (V4). */
  const lastCount = useRef(missingPhotos);
  if (missingPhotos !== null) lastCount.current = missingPhotos;
  const runRef = useRef<Run | null>(null);
  const countRequest = useRef(0);
  const countTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const messageTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const stopTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const showMessage = useCallback((next: { notice?: ActorPhotoNotice; error?: string }) => {
    clearTimeout(messageTimer.current);
    setNotice(next.notice ?? null);
    setError(next.error ?? "");
    if (!next.notice && !next.error) return;
    messageTimer.current = setTimeout(() => { setNotice(null); setError(""); }, ACTOR_PHOTO_NOTICE_MS);
  }, []);

  /** APH-R3: only the host knows who is missing; no button until it has answered.
   *  V4: a failed read is made once more; after that the last count brings the button back. */
  const readMissing = useCallback(() => {
    const request = ++countRequest.current;
    clearTimeout(countTimer.current);
    latest.current.onMissingChange(null);
    const read = (onFailure: () => void) => {
      port.entitiesPage({ expectedSessionId: sessionId, kind: "actor", sort: "count", query: null, limit: 1 }).then(
        (page) => { if (request === countRequest.current) latest.current.onMissingChange(page.missingPhotos ?? null); },
        () => { if (request === countRequest.current) onFailure(); },
      );
    };
    read(() => {
      countTimer.current = setTimeout(() => read(() => {
        // The list may have brought a newer count meanwhile.
        if (latest.current.missingPhotos === null) latest.current.onMissingChange(lastCount.current);
      }), ACTOR_PHOTO_REPEAT_MS);
    });
  }, [port, sessionId]);

  const apply = useCallback((run: Run, event: LibraryActorPhotoProgress) => {
    if (run.ended) return;
    setProgress({ done: event.done, total: event.total });
    if (event.state === "running") return;
    run.ended = true;
    clearTimeout(stopTimer.current);
    setPhase("idle");
    if (!run.stopping) {
      const ended = event.state === "stopped" ? null : actorPhotoNoticeFor(event);
      if (!latest.current.inView && ended) {
        latest.current.onPublishFeedback?.(actorPhotoNoticeText(ended), ended.kind === "failed" ? "alert" : "check");
      }
      showMessage(ended ? { notice: ended } : {});
    }
    readMissing();
  }, [readMissing, showMessage]);

  const cancel = useCallback((run: Run, jobId: string) => {
    port.actorPhotosCancel({ expectedSessionId: sessionId, jobId }).catch(() => {
      if (runRef.current !== run || run.ended) return;
      clearTimeout(stopTimer.current);
      run.stopping = false;
      setPhase("running");
      showMessage({ error: zhCN.library.scrape.error });
    });
  }, [port, sessionId, showMessage]);

  useEffect(() => {
    let disposed = false;
    let remove: (() => void) | undefined;
    const subscription = port.onActorPhotosProgress?.((event) => {
      if (disposed || event.sessionId !== sessionId) return;
      // The photo is in the library whatever has become of the run, and the host names it only once.
      if (event.changed.length) latest.current.onChanged(event.changed);
      const run = runRef.current;
      if (!run) return;
      if (run.jobId === null) run.early.push(event);
      else if (event.jobId === run.jobId) apply(run, event);
    });
    void subscription?.then((off) => { if (disposed) off(); else remove = off; }).catch(() => undefined);
    return () => {
      disposed = true;
      remove?.();
      clearTimeout(messageTimer.current);
      clearTimeout(stopTimer.current);
      clearTimeout(countTimer.current);
      countRequest.current += 1;
      const run = runRef.current;
      runRef.current = null;
      if (!run || run.ended || run.stopping) return;
      run.stopping = true;
      if (run.jobId !== null) port.actorPhotosCancel({ expectedSessionId: sessionId, jobId: run.jobId }).catch(() => undefined);
    };
  }, [apply, port, sessionId]);

  const start = useCallback(() => {
    const open = runRef.current;
    if (open && !open.ended && !open.stopping) return;
    const total = latest.current.missingPhotos ?? 0;
    if (total <= 0) return;
    const run: Run = { jobId: null, early: [], stopping: false, ended: false };
    runRef.current = run;
    clearTimeout(stopTimer.current);
    showMessage({});
    setPhase("running");
    latest.current.onPublishFeedback?.(zhCN.library.actorPhotos.started, "check");
    setProgress({ done: 0, total });
    port.actorPhotosStart({ expectedSessionId: sessionId, requestId: newRequestId() }).then((started) => {
      run.jobId = started.jobId;
      // Stopped, or the page has gone, before the job had a name.
      if (run.stopping) cancel(run, started.jobId);
      if (runRef.current !== run) return;
      setProgress({ done: 0, total: started.total });
      for (const event of run.early.splice(0)) if (event.jobId === started.jobId) apply(run, event);
    }, () => {
      run.ended = true;
      if (runRef.current !== run) return;
      clearTimeout(stopTimer.current);
      setPhase("idle");
      if (!run.stopping) showMessage({ error: zhCN.library.scrape.error });
    });
  }, [apply, cancel, port, sessionId, showMessage]);

  const stop = useCallback(() => {
    const run = runRef.current;
    if (!run || run.ended || run.stopping) return;
    run.stopping = true;
    setPhase("stopping");
    showMessage({});
    stopTimer.current = setTimeout(() => { setPhase("idle"); readMissing(); }, ACTOR_PHOTO_STOP_MS);
    if (run.jobId !== null) cancel(run, run.jobId);
  }, [cancel, readMissing, showMessage]);

  return {
    running: phase === "running", stopping: phase === "stopping",
    done: progress.done, total: progress.total, notice, error, start, stop,
  };
}
