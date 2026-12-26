import { useEffect, useRef } from "react";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { zhCN } from "../../../locales/zh-CN";
import { useScrapeJobState } from "../scrapeJob";

const text = zhCN.library.scrape;

/** LIB-B33 / LIB-B71: the two questions before results are dropped, shared by the page and the ball. */
export function ScrapeStopDialog({ action, onClose, onConfirm }: {
  action: "stop" | "discard";
  onClose: () => void;
  onConfirm: () => void;
}) {
  const stop = action === "stop";
  // The look-up goes on behind the question: the number is the present one, and another job was not asked about.
  const count = useScrapeJobState((state) => state.lookup.dropCount);
  const jobId = useScrapeJobState((state) => state.jobId);
  const asked = useRef(jobId);
  useEffect(() => { if (jobId !== asked.current) onClose(); }, [jobId, onClose]);
  if (jobId !== asked.current) return null;
  return (
    <ConfirmDialog
      tier="destructive"
      title={stop ? text.stopConfirmTitle : text.discardResultsConfirmTitle}
      body={stop ? text.stopConfirmBody(count) : text.discardResultsConfirmBody(count)}
      confirmLabel={stop ? text.stop : text.discardResults}
      cancelLabel={text.cancel}
      onClose={onClose}
      onConfirm={onConfirm}
    />
  );
}
