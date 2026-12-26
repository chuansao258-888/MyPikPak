import { useContext, useState } from "react";
import { FloatingBubble, type FloatingBubbleProps } from "../features/floating-bubble";
import { ScrapeJobContext, ScrapeStopDialog, useScrapeJobActions } from "../features/library";
import { zhCN } from "../locales/zh-CN";
import { useScrapeBall } from "./hooks/useScrapeBall";

export function ScrapeBall(props: FloatingBubbleProps) {
  const scrape = useScrapeBall();
  const actions = useScrapeJobActions();
  const store = useContext(ScrapeJobContext);
  const [confirm, setConfirm] = useState<{ action: "stop" | "discard"; count: number } | null>(null);
  // SCT-6: the ball has no place for the reason, so a refused stop is an error of the page.
  const run = () => {
    setConfirm(null);
    void actions.stopPreview().then((stopped) => { if (!stopped) props.onError?.(zhCN.library.scrape.error); });
  };
  return <>
    <FloatingBubble {...props} scrape={scrape} onScrapeAction={(action) => {
      const dropCount = store.getState().lookup.dropCount;
      if (action === "stop_writing") actions.stopWriting();
      else if (action === "stop" && dropCount === 0) run();
      else setConfirm({ action, count: dropCount });
    }} />
    {confirm ? <ScrapeStopDialog {...confirm} onClose={() => setConfirm(null)} onConfirm={run} /> : null}
  </>;
}
