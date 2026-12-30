import { useCallback, useEffect, useState } from "react";
import type { DuplicateScope, DuplicatesPort } from "../../domain/duplicates";
import type { AppRoute } from "../routes";

export function useDuplicatesFlow({ sessionId, port, activePage, setActivePage }: {
  sessionId: string; port?: DuplicatesPort; activePage: AppRoute; setActivePage: (page: AppRoute) => void;
}) {
  const [scope, setScope] = useState<DuplicateScope | null>(null);
  const [openToken, setOpenToken] = useState(0);
  const [returnPage, setReturnPage] = useState<AppRoute>("files");
  const open = useCallback((next: DuplicateScope) => {
    if (!port) return;
    setReturnPage(activePage === "duplicates" ? returnPage : activePage);
    setScope(next);
    setOpenToken((n) => n + 1);
    setActivePage("duplicates");
  }, [activePage, port, returnPage, setActivePage]);
  const back = useCallback(() => setActivePage(returnPage), [returnPage, setActivePage]);
  useEffect(() => { setScope(null); setOpenToken(0); setActivePage("files"); }, [sessionId, setActivePage]);
  return { open, back, scope, openToken, returnPage, active: activePage === "duplicates" && scope !== null };
}
