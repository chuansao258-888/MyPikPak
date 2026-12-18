import { Channel } from "@tauri-apps/api/core";
import type { AuthPortError, LoginMethod, SessionPort } from "../features/login";
import { callIpc, normalizeIpcError } from "./client";
import { commands } from "./commands";
import { type LoginAttemptEvent_Deserialize as LoginAttemptEvent, type SessionEventDto_Deserialize as SessionEvent, type SessionLoginMethodInput, type SessionProjectionDto, type SessionProjectionDto_Serialize as SessionProjection } from "./generated/bindings";

function toWireMethod(method: LoginMethod): SessionLoginMethodInput {
  switch (method.kind) {
    case "provider":
      return { kind: "provider", provider: method.provider };
    case "password":
      return { kind: "password", username: method.username, password: method.password };
    case "phoneCode":
      return { kind: "phone_code", phone: method.phone };
    case "qrCode":
      return { kind: "qr_code" };
  }
}

export function createSessionAdapter() {
  const attempts = new Map<string, () => void>();
  const listeners = new Set<() => void>();

  const sessionPort: SessionPort = {
    async startLogin(method, callbacks) {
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
          case "code_sent":
            callbacks.onCodeSent(event.attemptId);
            break;
          case "qr_ready":
            callbacks.onQrReady(event.attemptId, event.svg, event.expiresInSecs);
            break;
          case "qr_scanned":
            callbacks.onQrScanned(event.attemptId);
            break;
          case "waiting_scan":
            callbacks.onWaitingScan(event.attemptId);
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
        const response = await callIpc("session_start_login", () => commands.sessionStartLogin({
          method: toWireMethod(method),
        }, channel));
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
          void callIpc("session_cancel_login", () => commands.sessionCancelLogin({ attemptId: response.attemptId })).catch(() => undefined);
        }
        return response;
      } catch (error) {
        close();
        throw error;
      }
    },
    async cancelLogin(attemptId) {
      attempts.get(attemptId)?.();
      await callIpc("session_cancel_login", () => commands.sessionCancelLogin({ attemptId }));
    },
    async submitLoginCode(attemptId, code) {
      await callIpc("session_submit_login_code", () => commands.sessionSubmitLoginCode({ attemptId, code }));
    },
    async logout(sessionId) {
      await callIpc("session_logout", () => commands.sessionLogout({ expectedSessionId: sessionId }));
    },
  };

  let resyncCurrent: ((expectedSessionId: string) => Promise<void>) | undefined;

  function attach(
    onProjection: (projection: SessionProjection) => void,
    onError: (error: AuthPortError) => void,
  ) {
    const queued = new Map<number, SessionEvent>();
    let active = true;
    let revision = -1;
    let pending: Promise<void> | null = null;
    let identity: string | null = null;
    let recovering = false;
    let lastGap = -1;

    const ownsSubscription = () => active && resyncCurrent === resync;

    function apply(projection: SessionProjectionDto) {
      if (!ownsSubscription() || projection.revision <= revision) return;
      revision = projection.revision;
      identity = projection.session?.sessionId ?? null;
      for (const queuedRevision of queued.keys()) {
        if (queuedRevision <= revision) queued.delete(queuedRevision);
      }
      const { phase, session, sessionId, restoreRetrying, logoutFailure, signedOutReason } = projection;
      onProjection({
        phase, session: session ?? null, sessionId: sessionId ?? null, revision,
        restoreRetrying: Boolean(restoreRetrying),
        ...(signedOutReason ? { signedOutReason } : {}),
        logoutFailure: logoutFailure ? {
          revision: logoutFailure.revision,
          error: normalizeIpcError(logoutFailure.error),
        } : undefined,
      });
    }

    function drain() {
      if (!ownsSubscription()) return;
      while (revision >= 0 && !recovering) {
        const next = queued.get(revision + 1);
        if (!next) break;
        apply(next);
      }
      const gap = Math.max(-1, ...queued.keys());
      if (gap > lastGap && !pending) {
        lastGap = gap;
        recovering = true;
        void read().catch(() => undefined);
      }
    }

    function read() {
      if (pending) return pending;
      const requestedIdentity = identity;
      const requestedAt = revision;
      const stillCurrent = () => ownsSubscription() && identity === requestedIdentity;
      pending = callIpc("session_get", () => commands.sessionGet()).then((projection) => {
        if (stillCurrent()) apply(projection);
      }).catch((error: AuthPortError) => {
        if (stillCurrent() && revision <= Math.max(0, requestedAt)) onError(error);
        if (stillCurrent()) throw error;
      }).finally(() => {
        pending = null;
        recovering = false;
        drain();
      });
      return pending;
    }

    async function resync(expectedSessionId: string) {
      if (ownsSubscription() && identity === expectedSessionId) await read();
    }
    resyncCurrent = resync;

    const channel = new Channel<SessionEvent>((event) => {
      if (!ownsSubscription() || event.revision <= revision) return;
      if (event.kind === "snapshot") {
        apply(event);
      } else {
        queued.set(event.revision, event);
      }
      drain();
    });
    void read().catch(() => undefined);
    void callIpc("session_subscribe", () => commands.sessionSubscribe(channel)).catch((error: AuthPortError) => {
      if (ownsSubscription()) onError(error);
    });

    return () => {
      active = false;
      if (resyncCurrent === resync) resyncCurrent = undefined;
      channel.onmessage = () => {};
      queued.clear();
      for (const close of listeners) close();
    };
  }

  return {
    sessionPort,
    sessionControl: {
      attach,
      async resync(expectedSessionId: string) {
        await resyncCurrent?.(expectedSessionId);
      },
      async retryLogout(retryRevision: number) {
        await callIpc("session_logout", () => commands.sessionLogout({ retryRevision }));
      },
    },
  };
}
