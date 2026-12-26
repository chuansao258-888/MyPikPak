import { useContext, useEffect, useRef, useState } from "react";
import { FloatingBubble, type FloatingBubbleProps } from "../features/floating-bubble";
import { ScrapeJobContext, ScrapeStopDialog, useScrapeJobActions, useScrapeJobState, type ScrapeJobState } from "../features/library";
import { zhCN } from "../locales/zh-CN";
import { useScrapeBall } from "./hooks/useScrapeBall";

/** SCT-8: after a reload of the window the core holds results that the list does not have yet. */
const lacksResults = (state: ScrapeJobState) => state.ready && state.lookup.visible && state.rows.length < state.lookup.total;

export function ScrapeBall({ pageShown = false, ...props }: FloatingBubbleProps & {
  /** The page 刮削 is on the screen and tells the error itself. */
  pageShown?: boolean;
}) {
  const scrape = useScrapeBall();
  const actions = useScrapeJobActions();
  const store = useContext(ScrapeJobContext);
  const [asking, setAsking] = useState<"stop" | "discard" | null>(null);
  const lacking = useScrapeJobState(lacksResults);
  useEffect(() => { if (lacking) void actions.loadResults(); }, [actions, lacking]);
  // Which page is shown when the answer comes, not when 停止 was pressed.
  const shown = useRef(pageShown);
  shown.current = pageShown;
  // SCT-6: the ball has no place for the reason, so a refused stop is an error of the page.
  const run = () => {
    setAsking(null);
    void actions.stopPreview().then((stopped) => { if (!stopped && !shown.current) props.onError?.(zhCN.library.scrape.error); });
  };
  return <>
    <FloatingBubble {...props} scrape={scrape} onScrapeAction={(action) => {
      if (action === "stop_writing") actions.stopWriting();
      else if (action === "stop" && store.getState().lookup.dropCount === 0) run();
      else setAsking(action);
    }} />
    {asking ? <ScrapeStopDialog action={asking} onClose={() => setAsking(null)} onConfirm={run} /> : null}
  </>;
}
