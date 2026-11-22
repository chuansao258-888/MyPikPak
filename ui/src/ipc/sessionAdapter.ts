import { Channel } from "@tauri-apps/api/core";
import type { AuthPortError, SessionPort } from "../features/login";
import { callIpc, normalizeIpcError } from "./client";
import {
  commands,
  type LoginAttemptEvent_Deserialize as LoginAttemptEvent,
  type SessionEventDto_Deserialize as SessionEvent,
  type SessionProjectionDto,
  type SessionProjectionDto_Serialize as SessionProjection,
} from "./generated/bindings";

export function createSessionAdapter() {
  const attempts = new Map<string, () => void>();
  const listeners = new Set<() => void>();

  const sessionPort: SessionPort = {
    async startLogin(callbacks) {
      const early: LoginAttemptEvent[] = [];
      let attemptId: string | undefined;
      let timer: ReturnType<typeof setTimeout> | undefined;
      let seq = 0;
      let closed = false;
      const channel = new Channel<LoginAttemptEvent>((event) => {
        if (closed) return;
        if (!attemptId || timer !== undefined) {
          early.push(event);
          return;
        }
        deliver(event);
      });
      function close() {
        closed = true;
        if (timer !== undefined) clearTimeout(timer);
        early.length = 0;
        channel.onmessage = () => {};
        listeners.delete(close);
        if (attemptId) attempts.delete(attemptId);
      }
      function deliver(event: LoginAttemptEvent) {
        if (closed || event.attemptId !== attemptId || event.seq <= seq) return;
        seq = event.seq;
        switch (event.kind) {
          case "waiting_browser":
            callbacks.onWaitingBrowser(event.attemptId);
            break;
          case "verifying":
            callbacks.onReturnedToApp(event.attemptId);
            break;
          case "settled":
            close();
            if (event.result.ok && event.result.session) {
              callbacks.onResult({ ok: true, attemptId: event.attemptId, session: event.result.session });
            } else if (event.result.error) {
              callbacks.onResult({ ok: false, attemptId: event.attemptId, error: normalizeIpcError(event.result.error) });
            }
            break;
        }
      }
      listeners.add(close);
      try {
        const response = await callIpc(() => commands.sessionStartLogin({}, channel));
        if (!closed) {
          attemptId = response.attemptId;
          attempts.set(attemptId, close);
          // LoginPage must receive the attempt ID before any buffered callbacks.
          timer = setTimeout(() => {
            timer = undefined;
            const pending = early.splice(0).sort((a, b) => a.seq - b.seq);
            pending.forEach(deliver);
          }, 0);
        } else {
          void callIpc(() => commands.sessionCancelLogin({ attemptId: response.attemptId })).catch(() => undefined);
        }
        return response;
      } catch (error) {
        close();
        throw error;
      }
    },
    async cancelLogin(attemptId) {
      attempts.get(attemptId)?.();
      await callIpc(() => commands.sessionCancelLogin({ attemptId }));
    },
    async logout(sessionId) {
      await callIpc(() => commands.sessionLogout({ expectedSessionId: sessionId }));
    },
  };

  function attach(
    onProjection: (projection: SessionProjection) => void,
    onError: (error: AuthPortError) => void,
  ) {
    const queued = new Map<number, SessionEvent>();
    let active = true;
    let revision = -1;
    let reading = false;
    let recovering = false;
    let lastGap = -1;

    function apply(projection: SessionProjectionDto) {
      if (!active || projection.revision <= revision) return;
      revision = projection.revision;
      for (const queuedRevision of queued.keys()) {
        if (queuedRevision <= revision) queued.delete(queuedRevision);
      }
      const { phase, session, sessionId, logoutFailure } = projection;
      onProjection({
        phase, session: session ?? null, sessionId: sessionId ?? null, revision,
        logoutFailure: logoutFailure ? {
          revision: logoutFailure.revision,
          error: normalizeIpcError(logoutFailure.error),
        } : undefined,
      });
    }

    function drain() {
      if (!active) return;
      while (revision >= 0 && !recovering) {
        const next = queued.get(revision + 1);
        if (!next) break;
        apply(next);
      }
      if (queued.size > 0) {
        recovering = true;
        read(false);
      }
    }

    function read(initial: boolean) {
      if (!active || reading) return;
      if (!initial) {
        const gap = Math.max(...queued.keys());
        if (gap === lastGap) return;
        lastGap = gap;
      }
      reading = true;
      const requestedAt = revision;
      void callIpc(commands.sessionGet).then(apply).catch((error: AuthPortError) => {
        if (active && revision <= Math.max(0, requestedAt)) onError(error);
      }).finally(() => {
        reading = false;
        recovering = false;
        drain();
      });
    }

    const channel = new Channel<SessionEvent>((event) => {
      if (!active || event.revision <= revision) return;
      if (event.kind === "snapshot" && !recovering) {
        apply(event);
      } else {
        queued.set(event.revision, event);
      }
      drain();
    });
    read(true);
    void callIpc(() => commands.sessionSubscribe(channel)).catch((error: AuthPortError) => {
      if (active) onError(error);
    });

    return () => {
      active = false;
      channel.onmessage = () => {};
      queued.clear();
      for (const close of listeners) close();
    };
  }

  return {
    sessionPort,
    sessionControl: {
      attach,
      async retryLogout(retryRevision: number) {
        await callIpc(() => commands.sessionLogout({ retryRevision }));
      },
    },
  };
}
