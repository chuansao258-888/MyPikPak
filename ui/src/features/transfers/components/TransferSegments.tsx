import { SegmentedControl } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export type TransferSegment = "download" | "upload" | "cloud" | "scrape";

const LABELS: Record<TransferSegment, string> = {
  download: zhCN.uploads.downloadTab,
  upload: zhCN.uploads.title,
  cloud: zhCN.cloud.entry,
  scrape: zhCN.transfers.scrapeTab,
};

/** SCT-1: the segments of 传输, one node for the header of every page behind them. */
export function TransferSegments({ segments, value, onChange }: {
  segments: readonly TransferSegment[];
  value: TransferSegment;
  onChange: (segment: TransferSegment) => void;
}) {
  return (
    <SegmentedControl className="mp-transfer-scope mp-lit" ariaLabel={zhCN.transfers.queueSwitchAriaLabel}
      value={value} onChange={onChange}
      options={segments.map((segment) => ({ value: segment, label: LABELS[segment] }))} />
  );
}

/** The pressed segment of the control inside a page. */
export function queryPressedSegment(page: HTMLElement | null): HTMLElement | null {
  return page?.querySelector<HTMLElement>('.mp-transfer-scope [aria-pressed="true"]') ?? null;
}
