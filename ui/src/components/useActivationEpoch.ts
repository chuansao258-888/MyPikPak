import { useEffect, useRef, useState } from "react";

/** Counts how often a kept page came back into view, so that what belongs to one view can tell. */
export function useActivationEpoch(active: boolean): number {
  const [epoch, setEpoch] = useState(0);
  const wasActive = useRef(active);
  useEffect(() => {
    if (active && !wasActive.current) setEpoch((n) => n + 1);
    wasActive.current = active;
  }, [active]);
  return epoch;
}
