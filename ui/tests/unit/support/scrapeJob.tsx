import { useLayoutEffect, useRef, type ComponentProps } from "react";
import { zhCN } from "../../../src/locales/zh-CN";
import type { LibraryPort, LibraryWork } from "../../../src/domain/library";
import { ScrapeRow } from "../../../src/features/library/components/ScrapeRow";
import { LibraryPage as Page } from "../../../src/features/library/LibraryPage";
import {
  ScrapeJobContext, ScrapeJobHost, useScrapeJob as useJob, useScrapeJobStore, type ScrapeJob, type ScrapeJobStore,
} from "../../../src/features/library/scrapeJob";

/** The job as one object, in the component that calls it. */
export function useScrapeJob(
  port: LibraryPort, sessionId: string, reload: () => Promise<void>, works: LibraryWork[] = [], subtitles?: { checked: boolean; set: (checked: boolean) => void },
  folderName?: (folderId: string) => Promise<string>,
): ScrapeJob {
  const library = useRef({ reload, works });
  library.current = { reload, works };
  const { state, actions } = useJob({ port, sessionId, library, subtitles, folderName });
  useLayoutEffect(() => actions.learnNames(), [works.length]);
  return { ...state, ...actions };
}

const text = zhCN.library.scrape;

/** The rows of a look-up of many works without the frame of the page 刮削, which has tests of its own. */
export function ScrapeList({ job }: { job: ScrapeJob }) {
  return <section aria-label="刮削">
    <output>{`${job.lookup.done} / ${job.lookup.total}`}</output>
    <label><input type="checkbox" checked={job.overwrite} onChange={(event) => job.setOverwrite(event.target.checked)} />{text.overwrite}</label>
    <ul>{job.rows.map((row) => <ScrapeRow key={row.work.folderId} job={job} row={row} />)}</ul>
    <button type="button" disabled={!job.writable.some((row) => row.checked)}
      onClick={() => void job.commitWorks(job.writable.filter((row) => row.checked).map((row) => row.work.folderId))}>{text.commit}</button>
  </section>;
}

let mounted: ScrapeJobStore;
/** The store of the 影库 that was mounted last. */
export const pageJob = () => mounted;

/** 影库 with the host of the app around it; its first reads run at once. */
export function LibraryPage({ openResults, ...props }: ComponentProps<typeof Page> & { openResults?: () => void }) {
  const store = useScrapeJobStore();
  mounted = store;
  return <ScrapeJobContext.Provider value={store}>
    <ScrapeJobHost key={props.sessionId} store={store} libraryPort={props.libraryPort} sessionId={props.sessionId} accountKey={props.accountKey} openResults={openResults} />
    <Page {...props} />
  </ScrapeJobContext.Provider>;
}

window.requestIdleCallback ??= (run) => { run({ didTimeout: false, timeRemaining: () => 0 }); return 0; };
