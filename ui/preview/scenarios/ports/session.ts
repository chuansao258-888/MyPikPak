import type { LoginMethod, SessionPort, SessionStartCallbacks } from "../../../src/features/login";
import type { PreviewPortsOptions } from "./types";
import { showcaseAccount } from "../showcase";

export interface SessionPreviewState {
  attemptCounter: number; activeTimers: Map<string, number[]>; authAttempts: number; activeSessionId: string | null;
  attemptCallbacks: Map<string, SessionStartCallbacks>; phoneWrongCodeUsed: boolean;
}

export function createSyntheticSessionPort(options: PreviewPortsOptions, state: SessionPreviewState, baseDelay: number): SessionPort {
  const showcaseLabel = options.scenario === "showcase" ? showcaseAccount.label : undefined;
  const clearTimers = (attemptId: string) => {
    const ids = state.activeTimers.get(attemptId) ?? [];
    for (const id of ids) window.clearTimeout(id);
    state.activeTimers.delete(attemptId);
  };
  const fakeQrSvg = (seed: number) => {
    const cells: string[] = [];
    for (let y = 0; y < 21; y += 1) {
      for (let x = 0; x < 21; x += 1) {
        const inFinder = (x < 7 && y < 7) || (x > 13 && y < 7) || (x < 7 && y > 13);
        const finderRing = inFinder && (x % 6 === 0 || y % 6 === 0 || (x > 1 && x < 5 && y > 1 && y < 5) || (x > 15 && (x - 14) % 4 !== 2) || (y > 15 && (y - 14) % 4 !== 2));
        if (finderRing || (!inFinder && (x * 31 + y * 17 + seed * 7) % 5 < 2)) cells.push(`<rect x="${x}" y="${y}" width="1" height="1"/>`);
      }
    }
    return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" shape-rendering="crispEdges"><rect width="21" height="21" fill="#ffffff"/><g fill="#111111">${cells.join("")}</g></svg>`;
  };  const sessionPort: SessionPort = {
    async startLogin(method: LoginMethod, callbacks: SessionStartCallbacks) {
      state.authAttempts += 1;
      if (options.scenario === "auth-launch-fail" && state.authAttempts === 1) {
        throw {
          code: "launch_failed",
          messageKey: "auth.launch_failed",
          retry: "manual",
        };
      }

      state.attemptCounter += 1;
      const attemptId = `preview-attempt-${state.attemptCounter}`;
      const waitMs = options.scenario === "auth-slow" ? 900 : baseDelay;
      const verifyMs = options.scenario === "auth-slow" ? 250 : baseDelay;
      state.attemptCallbacks.set(attemptId, callbacks);
      const timers: number[] = [];

      const finish = () => {
        if (options.scenario === "auth-storage-fail" && state.authAttempts === 1) {
          callbacks.onResult({
            ok: false,
            attemptId,
            error: {
              code: "storage_failed",
              messageKey: "auth.storage_failed",
              retry: "manual",
            },
          });
          return;
        }
        const sessionId = `fixture-session-${state.attemptCounter}`;
        state.activeSessionId = sessionId;
        callbacks.onResult({
          ok: true,
          attemptId,
          session: {
            sessionId,
            accountLabel: showcaseLabel ?? (state.attemptCounter % 2 === 1 ? "演示账号 A" : "演示账号 B"),
          },
        });
      };

      if (method.kind === "provider") {
        callbacks.onWaitingBrowser(attemptId);
        timers.push(window.setTimeout(() => {
          callbacks.onReturnedToApp(attemptId);
        }, waitMs));
        timers.push(window.setTimeout(finish, waitMs + verifyMs));
      } else if (method.kind === "password") {
        if (options.scenario === "lgn-password-denied") {
          timers.push(window.setTimeout(() => {
            callbacks.onResult({
              ok: false,
              attemptId,
              error: { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" },
            });
          }, waitMs));
        } else {
          timers.push(window.setTimeout(() => {
            callbacks.onReturnedToApp(attemptId);
          }, waitMs));
          timers.push(window.setTimeout(finish, waitMs + verifyMs));
        }
      } else if (method.kind === "phoneCode") {
        timers.push(window.setTimeout(() => {
          callbacks.onCodeSent(attemptId);
        }, waitMs));
      } else {
        const expiring = options.scenario === "lgn-qr-expired";
        const denied = options.scenario === "lgn-qr-denied";
        // Fixed pacing so the QR states remain observable even with delayMs=0.
        timers.push(window.setTimeout(() => {
          callbacks.onQrReady(attemptId, fakeQrSvg(state.attemptCounter), expiring ? 3 : 120);
        }, 200));
        timers.push(window.setTimeout(() => {
          callbacks.onWaitingScan(attemptId);
        }, 500));
        if (expiring) {
          timers.push(window.setTimeout(() => {
            callbacks.onResult({
              ok: false,
              attemptId,
              error: { code: "auth_expired", messageKey: "auth.expired", retry: "manual" },
            });
          }, 3200));
        } else if (options.scenario === "lgn-qr-scanned") {
          // R12d-②: the phone scanned and the desktop waits for consent.
          timers.push(window.setTimeout(() => callbacks.onQrScanned(attemptId), 900));
        } else if (denied) {
          // R12: the poll sees access_denied while the ticket itself is still valid.
          timers.push(window.setTimeout(() => {
            callbacks.onResult({
              ok: false,
              attemptId,
              error: { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" },
            });
          }, 1200));
        } else {
          timers.push(window.setTimeout(finish, 1600));
        }
      }

      state.activeTimers.set(attemptId, timers);
      return { attemptId };
    },

    async submitLoginCode(attemptId: string, code: string) {
      const callbacks = state.attemptCallbacks.get(attemptId);
      if (!callbacks) {
        throw { code: "session_changed", messageKey: "session.changed", retry: "none" };
      }
      if (options.scenario === "lgn-phone-wrong-code" && !state.phoneWrongCodeUsed) {
        state.phoneWrongCodeUsed = true;
        throw { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" };
      }
      void code;
      const waitMs = baseDelay;
      const settled = options.scenario === "lgn-phone-unregistered"
        ? () => {
            callbacks.onResult({
              ok: false,
              attemptId,
              error: { code: "phone_not_registered", messageKey: "auth.phone_not_registered", retry: "manual" },
            });
          }
        : () => {
            const sessionId = `fixture-session-${state.attemptCounter}`;
            state.activeSessionId = sessionId;
            callbacks.onResult({
              ok: true,
              attemptId,
              session: { sessionId, accountLabel: showcaseLabel ?? "演示账号 A" },
            });
          };
      window.setTimeout(() => {
        callbacks.onReturnedToApp(attemptId);
      }, waitMs);
      window.setTimeout(settled, waitMs * 2);
    },

    async cancelLogin(attemptId: string) {
      clearTimers(attemptId);
      state.attemptCallbacks.delete(attemptId);
    },

    async logout(sessionId: string) {
      if (state.activeSessionId === sessionId) {
        state.activeSessionId = null;
      }
    },
  };
  return sessionPort;
}
