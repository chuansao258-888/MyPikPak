import { Button, InlineNotice } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { SiteCheckState } from "../scrapeJob/siteCheck";

const text = zhCN.library.scrape.siteCheck;

export interface SiteCheckNoticeProps {
  count: number;
  needed: boolean;
  state: SiteCheckState;
  onOpen: () => void;
}

// reuse-ignore: the words and the button of the site check; InlineNotice draws them.
export function SiteCheckNotice({ count, needed, state, onOpen }: SiteCheckNoticeProps) {
  if (count < 1 && !needed) return null;
  const open = state === "open";
  return <InlineNotice
    tone="info"
    message={open ? text.waitingLine
      : state === "notPassed" ? count > 0 ? text.notPassed(count) : text.notPassedWithoutWorks
        : count > 0 ? text.line(count) : text.lineWithoutWorks}
    action={<Button size="sm" disabled={open} onClick={onOpen}>{open ? text.waitingButton : text.verify}</Button>}
  />;
}
