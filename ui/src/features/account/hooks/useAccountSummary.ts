import { useCallback, useEffect, useRef, useState } from "react";
import type { AccountPort, AccountSecuritySummary } from "../state/types";

export function useAccountSummary(port: AccountPort | undefined, sessionId: string, enabled = true) {
  const [summary, setSummary] = useState<AccountSecuritySummary | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState(false);
  const activeSessionRef = useRef(sessionId);
  activeSessionRef.current = sessionId;

  const loadSummary = useCallback(async () => {
    const expected = sessionId;
    setLoading(true);
    setError(false);
    try {
      if (!port) return;
      const result = await port.getSecuritySummary({ expectedSessionId: expected });
      if (activeSessionRef.current !== expected) return;
      setSummary(result);
    } catch {
      if (activeSessionRef.current !== expected) return;
      setError(true);
    } finally {
      if (activeSessionRef.current === expected) setLoading(false);
    }
  }, [port, sessionId]);

  useEffect(() => {
    setSummary(null);
    setError(false);
    setLoading(false);
  }, [sessionId]);

  useEffect(() => {
    if (enabled && port) void loadSummary();
  }, [enabled, loadSummary, port]);

  return { summary, loading, error, loadSummary };
}
