import { useCallback, useRef } from "react";
import { useScrapeJobState, type ScrapeJobState } from "../../features/library";
import { scrapeBallSection } from "./scrapeBallSection";

/** The ball renders only when something that it shows has changed. */
export function useScrapeBall() {
  const cache = useRef<{ value: ReturnType<typeof scrapeBallSection>; key: string } | null>(null);
  const select = useCallback((state: ScrapeJobState) => {
    const value = scrapeBallSection(state);
    const key = JSON.stringify(value);
    if (cache.current && cache.current.key === key) return cache.current.value;
    cache.current = { key, value };
    return value;
  }, []);
  return useScrapeJobState(select);
}
