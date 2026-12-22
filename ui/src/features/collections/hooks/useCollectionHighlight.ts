import { useEffect, useRef, useState } from "react";

export function useCollectionHighlight() {
  const [highlightedEntryIds, setHighlightedEntryIds] = useState<string[]>([]);
  const highlightTimer = useRef<number | null>(null);
  const [countPulseId, setCountPulseId] = useState<string | null>(null);
  const countPulseTimer = useRef<number | null>(null);
  useEffect(() => () => {
    if (highlightTimer.current !== null) window.clearTimeout(highlightTimer.current);
    if (countPulseTimer.current !== null) window.clearTimeout(countPulseTimer.current);
  }, []);
  const flashEntries = (entryIds: string[]) => {
    if (entryIds.length === 0) return;
    setHighlightedEntryIds(entryIds);
    if (highlightTimer.current !== null) window.clearTimeout(highlightTimer.current);
    highlightTimer.current = window.setTimeout(() => setHighlightedEntryIds([]), 600);
  };
  const pulseCount = (collectionId: string) => {
    setCountPulseId(collectionId);
    if (countPulseTimer.current !== null) window.clearTimeout(countPulseTimer.current);
    countPulseTimer.current = window.setTimeout(() => setCountPulseId(null), 600);
  };
  return { highlightedEntryIds, flashEntries, countPulseId, pulseCount };
}
