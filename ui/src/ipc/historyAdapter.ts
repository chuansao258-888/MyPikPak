import type {
  HistoryClearScope,
  HistoryEntry,
  HistoryFilter,
  HistoryPort,
  HistoryViewMode,
  HistoryViewPreference,
} from "../features/history";
import { callIpc, hasCapability } from "./client";
import { commands } from "./commands";
import { type CapabilitySnapshotDto, type HistoryClearScope as IpcHistoryClearScope, type HistoryEntryDto } from "./generated/bindings";

export const HISTORY_VIEW_MODE_KEY = "history.view_mode" as const;
export const HISTORY_FILTER_KEY = "history.filter" as const;

function mapHistoryEntry(dto: HistoryEntryDto): HistoryEntry {
  return {
    entryId: dto.entryId,
    eventId: dto.eventId,
    name: dto.entryName,
    category: dto.category === "text" || dto.category === "noPreview" ? "image" : dto.category,
    status: dto.status,
    updatedAt: dto.updatedTime || new Date(dto.updatedAt).toISOString(),
    positionMs: dto.positionMs,
    durationMs: dto.durationMs,
    thumbnailUrl: dto.thumbnail ?? null,
    playSeconds: dto.playSeconds,
    playDuration: dto.playDuration,
    available: dto.available,
  };
}

function mapScopeToIpc(scope: HistoryClearScope): IpcHistoryClearScope {
  return scope.kind === "all" ? "all" : { entry: scope.entryId };
}

function mapScopeFromIpc(scope: IpcHistoryClearScope): HistoryClearScope {
  return scope === "all" ? { kind: "all" } : { kind: "item", entryId: scope.entry };
}

function parseViewMode(raw: unknown): HistoryViewMode {
  return raw === "grid" ? "grid" : "list";
}

function parseFilter(raw: unknown): HistoryFilter {
  if (raw === "resumable" || raw === "unavailable") return raw;
  return "all";
}

export function createHistoryAdapter(capabilities: CapabilitySnapshotDto): {
  historyPort?: HistoryPort;
} {
  const canOpenMedia = hasCapability(capabilities, "media.stream.resolve");
  if (!canOpenMedia) {
    return {};
  }

  let lastView: HistoryViewPreference | null = null;

  const historyPort: HistoryPort = {
    async list({ filter, after, pageToken, expectedSessionId }) {
      const res = await callIpc("play_history_list", () =>
        commands.playHistoryList({
          filter,
          ...(after ? { after } : {}),
          ...(pageToken ? { pageToken } : {}),
          expectedSessionId,
        }));
      return {
        entries: res.entries.map(mapHistoryEntry),
        nextCursor: res.nextCursor,
        nextPageToken: res.nextPageToken,
      };
    },
    async snapshot({ filter, expectedSessionId }) {
      const res = await callIpc("play_history_snapshot", () => commands.playHistorySnapshot({ filter, expectedSessionId }));
      return res ? { entries: res.entries.map(mapHistoryEntry), nextCursor: res.nextCursor, nextPageToken: res.nextPageToken } : null;
    },
    async issueClearToken({ scope, expectedSessionId }) {
      const res = await callIpc("play_history_issue_clear_token", () =>
        commands.playHistoryIssueClearToken({
          scope: mapScopeToIpc(scope),
          expectedSessionId,
        }));
      return {
        token: res.token,
        affectedCount: res.affectedCount,
        scope: mapScopeFromIpc(res.scope),
      };
    },
    async clear({ scope, token, expectedSessionId }) {
      const res = await callIpc("play_history_clear", () =>
        commands.playHistoryClear({
          scope: mapScopeToIpc(scope),
          token,
          expectedSessionId,
        }));
      return {
        entries: res.entries.map(mapHistoryEntry),
        nextPageToken: res.nextPageToken ?? null,
        historyClearEpoch: res.historyClearEpoch,
      };
    },
    async deleteEntries({ entryIds, expectedSessionId }) {
      const res = await callIpc("play_history_delete", () =>
        commands.playHistoryDelete({ entryIds, expectedSessionId }));
      return {
        entries: res.entries.map(mapHistoryEntry),
        historyClearEpoch: res.historyClearEpoch,
      };
    },
    async getView({ expectedSessionId }): Promise<HistoryViewPreference> {
      const snapshot = await callIpc("settings_get", () =>
        commands.settingsGet({ expectedSessionId }));
      const modeEntry = snapshot.entries.find((e) => e.key === HISTORY_VIEW_MODE_KEY);
      const filterEntry = snapshot.entries.find((e) => e.key === HISTORY_FILTER_KEY);
      const nextView: HistoryViewPreference = {
        viewMode: parseViewMode(
          modeEntry?.value.kind === "text" ? modeEntry.value.value : undefined,
        ),
        filter: parseFilter(
          filterEntry?.value.kind === "text" ? filterEntry.value.value : undefined,
        ),
      };
      lastView = nextView;
      return nextView;
    },
    async setView({ viewMode, filter, expectedSessionId }) {
      const updates: Promise<unknown>[] = [];
      if (!lastView || lastView.viewMode !== viewMode) {
        updates.push(
          callIpc("settings_update", () =>
            commands.settingsUpdate({
              expectedSessionId,
              key: HISTORY_VIEW_MODE_KEY,
              value: { kind: "text", value: viewMode },
            })),
        );
      }
      if (!lastView || lastView.filter !== filter) {
        updates.push(
          callIpc("settings_update", () =>
            commands.settingsUpdate({
              expectedSessionId,
              key: HISTORY_FILTER_KEY,
              value: { kind: "text", value: filter },
            })),
        );
      }
      if (updates.length > 0) {
        await Promise.all(updates);
      }
      lastView = { viewMode, filter };
    },
  };

  return { historyPort };
}
