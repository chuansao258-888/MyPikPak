import { useEffect } from "react";

export interface SessionChangedNotice<ErrorType> {
  error: ErrorType;
  epoch: number;
}

/** Calls back only for the active request epoch and still-matching session. */
export function notifySessionChanged<ErrorType>(
  notice: SessionChangedNotice<ErrorType> | null,
  requestEpoch: number,
  stateSessionId: string,
  expectedSessionId: string,
  onSessionChanged: (error: ErrorType, expectedSessionId: string) => void,
): void {
  if (notice && notice.epoch === requestEpoch && stateSessionId === expectedSessionId) {
    onSessionChanged(notice.error, stateSessionId);
  }
}

/** Shared session-changed effect from a request result to the App callback. */
export function useSessionChangedNotice<ErrorType>(
  notice: SessionChangedNotice<ErrorType> | null,
  requestEpoch: number,
  stateSessionId: string,
  expectedSessionId: string,
  onSessionChangedRef: { current: (error: ErrorType, expectedSessionId: string) => void },
): void {
  useEffect(() => {
    notifySessionChanged(notice, requestEpoch, stateSessionId, expectedSessionId, onSessionChangedRef.current);
  }, [notice, requestEpoch, stateSessionId, expectedSessionId, onSessionChangedRef]);
}
