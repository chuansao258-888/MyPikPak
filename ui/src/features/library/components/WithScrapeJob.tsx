import type { ReactNode } from "react";
import { useScrapeJobActions, useScrapeJobState, type ScrapeJob } from "../scrapeJob";

/** Only what stands inside renders with each event of the job; the page around it does not. */
export function WithScrapeJob({ children }: { children: (job: ScrapeJob) => ReactNode }) {
  const state = useScrapeJobState((value) => value);
  const actions = useScrapeJobActions();
  return children({ ...state, ...actions });
}
