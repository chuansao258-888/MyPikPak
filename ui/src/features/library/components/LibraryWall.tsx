import type { ReactNode } from "react";
import { Button, EmptyState, ErrorState, LoadingState } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { useLibraryWorks } from "../hooks/useLibraryWorks";
import type { WallRows } from "../hooks/useWallRows";

interface Props {
  list: Pick<ReturnType<typeof useLibraryWorks>, "works" | "loaded" | "loading" | "error" | "appendError" | "loadNext">;
  wallRows: Pick<WallRows, "held" | "loadingDelayMs">;
  /** 重试 of the first page: the rows and everything that was read with them (V2). */
  onRetry: () => void;
  query?: string;
  onClearQuery?: () => void;
  /** The wall with what belongs to it (shelves, selection bar). */
  children: ReactNode;
}

/** U3: the one place for the read states of a poster wall, used by the works page and by every entity page.
 *  Without rows: the error with 重试, or the loading state. With rows: they stay, with the failure beside them.
 *  V12: rows that wait for the answer of another filter are inert. */
// reuse-ignore: read states of a wall that loads by itself (first page, reload, later page); PagedListFooter is the footer with a 加载更多 button
export function LibraryWall({ list, wallRows, onRetry, query, onClearQuery, children }: Props) {
  const text = zhCN.library;
  if (list.works.length === 0 && list.error) {
    return <ErrorState title={text.loadErrorTitle} description={list.error} retryLabel={text.retry}
      retrying={list.loading} onRetry={onRetry} />;
  }
  if (!wallRows.held && list.works.length === 0 && !list.loaded) {
    return <LoadingState variant="spinner" label={text.updating} delayMs={wallRows.loadingDelayMs} />;
  }
  if (!wallRows.held && !list.loading && list.loaded && !list.error && list.works.length === 0 && query?.trim()) {
    return <EmptyState icon="search" title={text.workSearchEmpty} description="" action={<Button onClick={onClearQuery}>{text.clearWorkSearch}</Button>} />;
  }
  return <>
    {list.error && <ErrorState variant="inline" title={list.error} description={list.error}
      retryLabel={text.retry} retrying={list.loading} onRetry={onRetry} />}
    <div className="mp-library-wall-rows" inert={wallRows.held}>{children}</div>
    {list.appendError && <ErrorState variant="inline" title={text.appendError} description={text.appendError}
      retryLabel={text.retry} retrying={list.loading} onRetry={() => void list.loadNext()} />}
    {list.loading && !wallRows.held && !list.error && !list.appendError && (
      <LoadingState variant="spinner" inline label={text.updating} delayMs={0} className="mp-library-loading" />
    )}
  </>;
}
