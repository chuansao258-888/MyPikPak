import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  HISTORY_FILTER_KEY,
  HISTORY_VIEW_MODE_KEY,
  createHistoryAdapter,
} from "../../src/ipc/historyAdapter";
import { commands, type CapabilityDescriptorDto } from "../../src/ipc/generated/bindings";

function cap(operationId: string, enabled: boolean): CapabilityDescriptorDto {
  return {
    operationId,
    enabled,
    capabilityFamily: "PK-MEDIA",
    surface: "LOCAL",
    evidenceLevel: "FIXTURE_TESTED",
    status: "CONFIRMED",
    implementedInModule: "M8",
  };
}

describe("historyAdapter", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it("hides historyPort when media.stream.resolve capability is disabled", () => {
    const { historyPort } = createHistoryAdapter({
      operations: [cap("media.stream.resolve", false)],
    });
    expect(historyPort).toBeUndefined();
  });

  it("wires list, issueClearToken, clear, and getView/setView via settingsGet/settingsUpdate", async () => {
    vi.spyOn(commands, "playHistoryList").mockResolvedValue({
      nextCursor: null,
      nextPageToken: null,
      entries: [
        {
          eventId: "event-1",
          entryId: "e-1",
          entryName: "样片.mp4",
          category: "video",
          status: "resumable",
          updatedAt: Date.parse("2026-11-22T10:00:00Z"),
          positionMs: 5000,
          durationMs: 60000,
          playSeconds: 5,
          playDuration: 60,
          updatedTime: "2026-11-22T10:00:00Z",
          thumbnail: null,
          available: true,
        },
      ],
    });
    vi.spyOn(commands, "playHistorySnapshot").mockResolvedValue({ entries: [], nextCursor: null, nextPageToken: null });
    vi.spyOn(commands, "playHistoryIssueClearToken").mockResolvedValue({
      token: "tok-1",
      scope: "all",
      affectedCount: 1,
    });
    vi.spyOn(commands, "playHistoryClear").mockResolvedValue({
      entries: [],
      nextPageToken: null,
      historyClearEpoch: 2,
    });
    vi.spyOn(commands, "settingsGet").mockResolvedValue({
      categories: [],
      recoveredKeys: [],
      entries: [
        { key: HISTORY_VIEW_MODE_KEY, value: { kind: "text", value: "grid" }, isDefault: false, pendingRestart: false } as never,
        { key: HISTORY_FILTER_KEY, value: { kind: "text", value: "resumable" }, isDefault: false, pendingRestart: false } as never,
      ],
      summary: {
        version: "0.1.0",
        buildChannel: "dev",
        defaultDirectoryLabel: "下载",
        notificationPermission: "unknown",
        loginItemState: "unknown",
        magnetProtocolState: "unknown",
        searchCacheBytes: 0,
        proxyHasPassword: false,
        activeProxyLabel: "",
        proxyAvailable: true,
        updateAvailable: false,
      },
    });
    const updateSpy = vi.spyOn(commands, "settingsUpdate").mockResolvedValue({
      status: "applied",
    });

    const { historyPort } = createHistoryAdapter({
      operations: [cap("media.stream.resolve", true)],
    });
    expect(historyPort).toBeDefined();

    const listRes = await historyPort!.list({ filter: "all", expectedSessionId: "s-1" });
    expect(listRes.entries).toHaveLength(1);
    expect(listRes.entries[0]!.name).toBe("样片.mp4");
    expect(await historyPort!.snapshot!({ filter: "all", expectedSessionId: "s-1" })).toEqual({
      entries: [],
      nextCursor: null,
      nextPageToken: null,
    });

    const tok = await historyPort!.issueClearToken({ scope: { kind: "all" }, expectedSessionId: "s-1" });
    expect(tok).toEqual({ token: "tok-1", affectedCount: 1, scope: { kind: "all" } });

    const cleared = await historyPort!.clear({ scope: { kind: "all" }, token: "tok-1", expectedSessionId: "s-1" });
    expect(cleared).toEqual({ entries: [], nextPageToken: null, historyClearEpoch: 2 });

    const view = await historyPort!.getView!({ expectedSessionId: "s-1" });
    expect(view).toEqual({ viewMode: "grid", filter: "resumable" });

    await historyPort!.setView!({ viewMode: "list", filter: "unavailable", expectedSessionId: "s-1" });
    expect(updateSpy).toHaveBeenCalledTimes(2);
    expect(updateSpy).toHaveBeenCalledWith({
      expectedSessionId: "s-1",
      key: HISTORY_VIEW_MODE_KEY,
      value: { kind: "text", value: "list" },
    });
    expect(updateSpy).toHaveBeenCalledWith({
      expectedSessionId: "s-1",
      key: HISTORY_FILTER_KEY,
      value: { kind: "text", value: "unavailable" },
    });

    // VI-06: changing only filter writes only history.filter; unchanged writes 0 keys.
    updateSpy.mockClear();
    await historyPort!.setView!({ viewMode: "list", filter: "all", expectedSessionId: "s-1" });
    expect(updateSpy).toHaveBeenCalledTimes(1);
    expect(updateSpy).toHaveBeenCalledWith({
      expectedSessionId: "s-1",
      key: HISTORY_FILTER_KEY,
      value: { kind: "text", value: "all" },
    });

    updateSpy.mockClear();
    await historyPort!.setView!({ viewMode: "list", filter: "all", expectedSessionId: "s-1" });
    expect(updateSpy).not.toHaveBeenCalled();
  });
});
