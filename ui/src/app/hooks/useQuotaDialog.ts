import { useCallback, useEffect, useState } from "react";

export interface QuotaRequest {
  origin: HTMLElement | null;
}

/**
 * SPC-B04: the one app-level 空间明细 entry. The account dialog and every
 * SpaceNotice open the same dialog through it instead of holding their own.
 */
export function useQuotaDialog(sessionId: string) {
  const [request, setRequest] = useState<QuotaRequest | null>(null);
  const openQuota = useCallback((origin: HTMLElement | null) => setRequest({ origin }), []);
  const closeQuota = useCallback(() => setRequest(null), []);
  useEffect(() => setRequest(null), [sessionId]);
  return { quotaRequest: request, openQuota, closeQuota };
}