import { useLayoutEffect, useRef, type ComponentProps } from "react";
import type { LibraryPort, LibraryWork } from "../../../src/domain/library";
import { LibraryPage as Page } from "../../../src/features/library/LibraryPage";
import {
  ScrapeJobContext, ScrapeJobHost, useScrapeJob as useJob, useScrapeJobStore, type ScrapeJob,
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

/** 影库 with the host of the app around it; its first reads run at once. */
export function LibraryPage(props: ComponentProps<typeof Page>) {
  const store = useScrapeJobStore();
  return <ScrapeJobContext.Provider value={store}>
    <ScrapeJobHost key={props.sessionId} store={store} libraryPort={props.libraryPort} sessionId={props.sessionId} accountKey={props.accountKey} />
    <Page {...props} />
  </ScrapeJobContext.Provider>;
}

window.requestIdleCallback ??= (run) => { run({ didTimeout: false, timeRemaining: () => 0 }); return 0; };
