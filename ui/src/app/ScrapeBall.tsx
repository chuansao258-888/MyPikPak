import { useContext, useState } from "react";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { FloatingBubble, type FloatingBubbleProps } from "../features/floating-bubble";
import { ScrapeJobContext, useScrapeJobActions } from "../features/library";
import { zhCN } from "../locales/zh-CN";
import { useScrapeBall } from "./hooks/useScrapeBall";

export function ScrapeBall(props: FloatingBubbleProps) {
  const scrape = useScrapeBall();
  const actions = useScrapeJobActions();
  const store = useContext(ScrapeJobContext);
  const [confirm, setConfirm] = useState<{ action: "stop" | "discard"; count: number } | null>(null);
  const text = zhCN.library.scrape;
  const run = () => { setConfirm(null); void actions.stopPreview(); };
  return <>
    <FloatingBubble {...props} scrape={scrape} onScrapeAction={(action) => {
      const dropCount = store.getState().lookup.dropCount;
      if (action === "stop_writing") actions.stopWriting();
      else if (action === "stop" && dropCount === 0) run();
      else setConfirm({ action, count: dropCount });
    }} />
    {confirm ? <ConfirmDialog tier="destructive"
      title={confirm.action === "stop" ? text.stopConfirmTitle : text.discardResultsConfirmTitle}
      body={confirm.action === "stop" ? text.stopConfirmBody(confirm.count) : text.discardResultsConfirmBody(confirm.count)}
      confirmLabel={confirm.action === "stop" ? text.stop : text.discardResults}
      cancelLabel={text.cancel} onClose={() => setConfirm(null)} onConfirm={run} /> : null}
  </>;
}
