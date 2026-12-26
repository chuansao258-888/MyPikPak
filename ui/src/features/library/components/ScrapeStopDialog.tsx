import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { zhCN } from "../../../locales/zh-CN";

const text = zhCN.library.scrape;

/** LIB-B33 / LIB-B71: the two questions before results are dropped, shared by the page and the ball. */
export function ScrapeStopDialog({ action, count, onClose, onConfirm }: {
  action: "stop" | "discard";
  count: number;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const stop = action === "stop";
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
