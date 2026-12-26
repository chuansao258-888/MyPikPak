import { Button, ProgressBar, TaskSummaryCard } from "../../../components";
import { Checkbox } from "../../../components/Checkbox";
import { zhCN } from "../../../locales/zh-CN";
import { useScrapeJobActions, useScrapeJobState } from "../scrapeJob";

const text = zhCN.library.scrape;

/** SCT-3 / SCT-4: what the look-up and the writes are doing, with one secondary button at a time. */
// reuse-ignore: fills TaskSummaryCard with the state of the look-up and the writes.
export function ScrapeSummaryCard({ count, onWrite, onAsk }: {
  /** How many works 写入云盘 takes now. */
  count: number;
  onWrite: () => void;
  onAsk: (action: "stop" | "discard") => void;
}) {
  const actions = useScrapeJobActions();
  const lookup = useScrapeJobState((state) => state.lookup);
  const writes = useScrapeJobState((state) => state.writeProgress);
  const overwrite = useScrapeJobState((state) => state.overwrite);
  const withSubtitles = useScrapeJobState((state) => state.withSubtitles);
  if (!lookup.visible && !writes.running) return null;

  const writeTitle = text.writingWorks(writes.done, writes.total);
  const writeBar = { value: writes.total ? writes.done / writes.total : null, label: writeTitle };
  const title = !lookup.visible ? writeTitle
    : lookup.running && !lookup.total ? text.reading
      : lookup.running ? text.lookupTitle(lookup.done, lookup.total) : text.lookupDoneTitle(lookup.done, lookup.total);
  const progress = lookup.visible ? { value: lookup.total ? lookup.done / lookup.total : null, label: title } : writeBar;
  const secondary = writes.running
    ? <Button variant="secondary" size="sm" onClick={actions.stopWriting}>{text.stopWriting}</Button>
    : <Button variant="secondary" size="sm" onClick={() => onAsk(lookup.running ? "stop" : "discard")}>
      {lookup.running ? text.stop : text.discardResults}
    </Button>;
  return (
    <TaskSummaryCard
      ariaLabel={text.lookupPanel}
      title={title}
      meta={lookup.visible ? text.lookupMatched(lookup.matched) : undefined}
      progress={progress}
      actions={<>
        {secondary}
        <Button variant="primary" size="sm" disabled={!count} onClick={onWrite}>{text.commitCount(count)}</Button>
      </>}
      note={lookup.running ? { tone: "quiet", icon: "info", text: text.lookupGoesOn } : undefined}
    >
      {lookup.visible && writes.running ? (
        <div className="mp-scrape-page-writes">
          <span>{writeTitle}</span>
          <ProgressBar value={writeBar.value} label={writeTitle} />
        </div>
      ) : null}
      <div className="mp-scrape-page-options">
        <Checkbox label={text.overwrite} checked={overwrite} onChange={actions.setOverwrite} />
        <Checkbox label={text.withSubtitles} checked={withSubtitles} onChange={actions.setWithSubtitles} />
      </div>
    </TaskSummaryCard>
  );
}
