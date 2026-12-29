import { useEffect, useRef, useState } from "react";

/**
 * Counts down in whole seconds while `active` is true, then calls `onClose`
 * once `delayMs` elapses. Returns the fallback ceiling when inactive.
 */
export function useAutoCloseCountdown(
  active: boolean,
  delayMs: number,
  onClose: () => void,
): number {
  const [countdown, setCountdown] = useState(0);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  useEffect(() => {
    if (!active) return;
    setCountdown(Math.max(1, Math.ceil(delayMs / 1000)));
    const tick = window.setInterval(() => setCountdown((value) => Math.max(0, value - 1)), 1_000);
    const timer = window.setTimeout(() => { if (mounted.current) onClose(); }, delayMs);
    return () => {
      window.clearInterval(tick);
      window.clearTimeout(timer);
    };
  }, [active, delayMs, onClose]);

  return countdown > 0 ? countdown : Math.max(1, Math.ceil(delayMs / 1000));
}
