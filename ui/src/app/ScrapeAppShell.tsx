import { AppShell, type AppShellProps } from "../components/AppShell";
import { transferActiveCount, type QueueSummary } from "../domain/queues";
import { useScrapeJobState } from "../features/library";
import { scrapeActiveCount } from "./hooks/scrapeBallSection";

/** SCT-6 b: the number at 传输 is the one of the ball. It reads the job here, so that the app does not render for it. */
// reuse-ignore: the shared AppShell with one number from the scrape job; nothing of the shell is repeated.
export function ScrapeAppShell({ summary, ...props }: AppShellProps & { summary: QueueSummary | null }) {
  const count = useScrapeJobState(scrapeActiveCount);
  const badge = transferActiveCount(summary, count);
  return <AppShell wallpaperSrc={props.wallpaperSrc} wallpaperStyle={props.wallpaperStyle} onWallpaperError={props.onWallpaperError}
    brandName={props.brandName} brandLogoSrc={props.brandLogoSrc} navAriaLabel={props.navAriaLabel}
    toolsAriaLabel={props.toolsAriaLabel} toolbarAriaLabel={props.toolbarAriaLabel}
    navItems={props.navItems.map((item) => item.id === "transfers" ? { ...item, badge } : item)}
    footerItems={props.footerItems} storageQuota={props.storageQuota} badgeDescription={props.badgeDescription}
    toolbarLeading={props.toolbarLeading} toolbarTrailing={props.toolbarTrailing}
    transitionKey={props.transitionKey} transitionDirection={props.transitionDirection}>{props.children}</AppShell>;
}
