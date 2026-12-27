import { Button, InlineNotice } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { SiteCheckState } from "../scrapeJob/siteCheck";

const text = zhCN.library.scrape.siteCheck;

export interface SiteCheckNoticeProps {
  count: number;
  state: SiteCheckState;
  onOpen: () => void;
}

// reuse-ignore: the words and the button of the site check; InlineNotice draws them.
export function SiteCheckNotice({ count, state, onOpen }: SiteCheckNoticeProps) {
  if (count < 1) return null;
  const open = state === "open";
  return <InlineNotice
    tone="info"
    message={open ? text.waitingLine : state === "notPassed" ? text.notPassed(count) : text.line(count)}
    action={<Button size="sm" disabled={open} onClick={onOpen}>{open ? text.waitingButton : text.verify}</Button>}
  />;
}
