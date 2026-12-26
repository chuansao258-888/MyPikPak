import { useEffect, useRef, type ReactNode, type RefObject } from "react";
import { LoadingState, PageHeader } from "../../components";
import { refreshCommand, usePagePanel } from "../../components/page";
import { zhCN } from "../../locales/zh-CN";

/** RCM-1: the page menu of what stands in for a page while it loads or after it failed to render. */
export function StandInPageMenu({ page, onRefresh }: { page: RefObject<HTMLElement | null>; onRefresh?: () => void }) {
  return usePagePanel({
    page, menuLabel: zhCN.shell.components.standInMenuLabel,
    commands: [refreshCommand({ label: zhCN.files.refreshLabel, disabled: !onRefresh, onSelect: () => onRefresh?.() })],
  });
}

/** Main-bundle fallbacks for lazy page chunks. */
export function PageShell({ title, controls, onPageReady }: {
  title: string;
  controls?: ReactNode;
  onPageReady?: (page: HTMLElement | null) => void;
}) {
  const page = useRef<HTMLDivElement>(null);
  useEffect(() => { onPageReady?.(page.current); }, [onPageReady]);
  return <div ref={page} className="mp-page-shell" data-page-shell={title} style={{ display: "flex", flexDirection: "column", flex: "1 1 auto", minHeight: 0 }}>
    <PageHeader title={title} controls={controls} controlsPlacement="start" />
    <LoadingState variant="skeleton" delayMs={0} />
    <StandInPageMenu page={page} />
  </div>;
}
