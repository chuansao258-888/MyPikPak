import { useCallback, useEffect, useState } from "react";
import type { AppendStatus } from "./useCloudTasks";

/** So a long history without a hit does not become an endless run of requests. */
const MAX_PAGES_IN_A_ROW = 5;

interface EmptyListFill {
  /** The next page of a list that has no row to show; null while there are rows or no more pages. */
  cursor: string | null;
  filter: string;
  inFlight: boolean;
  append: AppendStatus;
  loadMore: () => Promise<void>;
}

/**
 * UI-63: a list without rows asks for the next page by itself. `filling` is true while it does so.
 * `loadNext` is for a click: it counts as the first page of the next run.
 */
export function useEmptyListFill({ cursor, filter, inFlight, append, loadMore }: EmptyListFill) {
  const [pages, setPages] = useState(0);
  const lacksRows = cursor !== null;
  const filling = lacksRows && append !== "error" && (append === "loading" || pages < MAX_PAGES_IN_A_ROW);

  useEffect(() => { setPages(0); }, [filter, lacksRows]);
  useEffect(() => {
    if (!filling || inFlight) return;
    setPages((count) => count + 1);
    void loadMore();
  }, [filling, cursor, inFlight, loadMore]);

  const loadNext = useCallback(() => {
    setPages(1);
    void loadMore();
  }, [loadMore]);

  return { filling, loadNext };
}
