import type {
  HistoryClearScope,
  HistoryEntry,
  HistoryFilter,
  HistoryPort,
  HistoryViewMode,
} from "../../src/features/history";
import { makeSyntheticSvgUrl } from "./viewer";
import { type FirstCallSwitch, wrapFirstCall } from "./switches";

export type PreviewHistoryMode =
  | "history-list"
  | "history-grid"
  | "history-empty"
  | "history-error";

export function createSyntheticHistoryPort(
  mode: PreviewHistoryMode,
  initialEvents?: HistoryEntry[],
  listSwitch?: FirstCallSwitch,
  deleteFailMs?: number,
): HistoryPort {
  let viewMode: HistoryViewMode = mode === "history-grid" ? "grid" : "list";
  let savedFilter: HistoryFilter = "all";
  let initialLoadErrorPending = mode === "history-error";
  let initialLoadErrorBurstOpen = false;
  let epoch = 1;
  let tokenSeq = 0;

  // Server-shaped fixture: one file can carry several TYPE_PLAY events; the newest
  // event per file is the visible row (TOP-PR-3, hist-1 has two events).
  let events: HistoryEntry[] = initialEvents ??
    (mode === "history-empty"
      ? []
      : [
          {
            entryId: "hist-1",
            eventId: "hist-1-ev-new",
            name: "展览记录.mp4",
            category: "video",
            status: "resumable",
            updatedAt: "2026-11-22T18:30:00+08:00",
            positionMs: 198_000,
            durationMs: 4_344_000,
            thumbnailUrl: makeSyntheticSvgUrl("展览记录", 320, 180, 220),
          },
          {
            entryId: "hist-1",
            eventId: "hist-1-ev-old",
            name: "展览记录.mp4",
            category: "video",
            status: "resumable",
            updatedAt: "2026-11-15T09:10:00+08:00",
            positionMs: 60_000,
            durationMs: 4_344_000,
            thumbnailUrl: makeSyntheticSvgUrl("展览记录", 320, 180, 60),
          },
          {
            entryId: "hist-2",
            eventId: "hist-2-ev",
            name: "已删除样片.mp4",
            category: "video",
            status: "unavailable",
            updatedAt: "2026-11-22T14:10:00+08:00",
            positionMs: 65_000,
            durationMs: 1_200_000,
            thumbnailUrl: makeSyntheticSvgUrl("已失效", 320, 180, 0),
          },
          {
            entryId: "hist-3",
            eventId: "hist-3-ev",
            name: "旧日样片.mp4",
            category: "video",
            status: "resumable",
            updatedAt: "2026-11-21T20:15:00+08:00",
            positionMs: 0,
            durationMs: 720_000,
            thumbnailUrl: makeSyntheticSvgUrl("旧日样片", 320, 180, 35),
          },
          {
            entryId: "hist-4",
            eventId: "hist-4-ev",
            name: "旅行合集.mp4",
            category: "video",
            status: "resumable",
            updatedAt: "2026-11-18T11:00:00+08:00",
            positionMs: 45_000,
            durationMs: 600_000,
            thumbnailUrl: makeSyntheticSvgUrl("旅行合集", 320, 180, 150),
          },
          {
            entryId: "hist-5",
            eventId: "hist-5-ev",
            name: "去年年会.mp4",
            category: "video",
            status: "resumable",
            updatedAt: "2026-11-01T09:00:00+08:00",
            positionMs: 12_000,
            durationMs: 900_000,
            thumbnailUrl: makeSyntheticSvgUrl("去年年会", 320, 180, 275),
          },
        ]);

  // One row per file: the newest event wins, mirroring how the server page dedups.
  const rows = (): HistoryEntry[] => {
    const byEntry = new Map<string, HistoryEntry>();
    for (const event of events) {
      const seen = byEntry.get(event.entryId);
      if (!seen || Date.parse(event.updatedAt) > Date.parse(seen.updatedAt)) {
        byEntry.set(event.entryId, event);
      }
    }
    return [...byEntry.values()].sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt));
  };

  const issuedTokens = new Map<string, { scope: HistoryClearScope; sessionId: string }>();

  const filterEntries = (filter: HistoryFilter) => {
    const current = rows();
    if (filter === "all") return current;
    return current.filter((entry) => entry.status === filter);
  };

  const port: HistoryPort = {
    async list({ filter }) {
      if (initialLoadErrorPending) {
        if (!initialLoadErrorBurstOpen) {
          initialLoadErrorBurstOpen = true;
          // Fail same-turn StrictMode mount reads, then let the rendered retry succeed.
          queueMicrotask(() => {
            initialLoadErrorPending = false;
          });
        }
        throw { code: "storage_failed", retry: "manual" };
      }
      return {
        entries: filterEntries(filter),
        view: { viewMode, filter: savedFilter },
      };
    },
    async issueClearToken({ scope, expectedSessionId }) {
      const token = `hist-tok-${++tokenSeq}`;
      issuedTokens.set(token, { scope, sessionId: expectedSessionId });
      const affectedCount =
        scope.kind === "all"
          ? rows().length
          : rows().some((entry) => entry.entryId === scope.entryId)
            ? 1
            : 0;
      return { token, affectedCount, scope };
    },
    async clear({ scope, token, expectedSessionId }) {
      const record = issuedTokens.get(token);
      if (
        !record ||
        record.sessionId !== expectedSessionId ||
        record.scope.kind !== scope.kind ||
        (scope.kind === "item" &&
          record.scope.kind === "item" &&
          record.scope.entryId !== scope.entryId)
      ) {
        throw { code: "confirmation_invalidated", retry: "none" };
      }
      issuedTokens.delete(token);
      if (scope.kind === "all") {
        events = [];
      } else {
        events = events.filter((entry) => entry.entryId !== scope.entryId);
      }
      epoch += 1;
      return {
        entries: filterEntries(savedFilter),
        historyClearEpoch: epoch,
      };
    },
    // TOP-R7: no token; deleting a row removes every event of that file.
    async deleteEntries({ entryIds, expectedSessionId }) {
      if (!expectedSessionId.trim()) throw { code: "invalid_input", retry: "none" };
      if (entryIds.length === 0 || entryIds.length > 5_000) {
        throw { code: "invalid_input", retry: "none" };
      }
      const ids = new Set(entryIds);
      events = events.filter((entry) => !ids.has(entry.entryId));
      epoch += 1;
      return {
        entries: filterEntries(savedFilter),
        historyClearEpoch: epoch,
      };
    },
    async getView() {
      return { viewMode, filter: savedFilter };
    },
    async setView({ viewMode: nextViewMode, filter: nextFilter }) {
      viewMode = nextViewMode;
      savedFilter = nextFilter;
    },
  };
  wrapFirstCall(port, "deleteEntries", { delayMs: deleteFailMs, fail: deleteFailMs !== undefined });
  return wrapFirstCall(port, "list", listSwitch);
}
