import { renderHook } from "@testing-library/react";
import { onTestFinished, describe, expect, it, vi } from "vitest";
import { batchNoticeItems } from "../../src/domain/batchNotice";
import type { BatchItemResult, DrivePortError } from "../../src/domain/drive";
import { folderPickerLabels } from "../../src/domain/folderPickerLabels";
import {
  appendSeenCursor,
  beginAppendRequest,
  duplicateCursorError,
  failedAppendRequestState,
  failedInitialRequestState,
  isDuplicateCursor,
} from "../../src/domain/requestScope";
import { watchLoadMoreSentinel } from "../../src/components/loadMoreSentinel";
import { toggleSelectAll } from "../../src/domain/selection";
import { notifySessionChanged, useSessionChangedNotice } from "../../src/components/useSessionChangedNotice";

const portError = (overrides: Partial<DrivePortError> = {}): DrivePortError => ({
  code: "failed",
  messageKey: "drive.load_failed",
  retry: "manual",
  ...overrides,
});

describe("QR-R1 shared selection", () => {
  it("toggleSelectAll_selects_all_then_clears_and_keeps_other_state", () => {
    const state = {
      items: [{ id: "a" }, { id: "b" }],
      selectedIds: ["a"],
      selectionAnchorId: "a",
      viewMode: "list",
    };
    const all = toggleSelectAll(state);
    expect(all.selectedIds).toEqual(["a", "b"]);
    expect(all.selectionAnchorId).toBeNull();
    expect(all.viewMode).toBe("list");

    const cleared = toggleSelectAll(all);
    expect(cleared.selectedIds).toEqual([]);
    expect(cleared.selectionAnchorId).toBeNull();
  });

  it("toggleSelectAll_selects_all_for_stale_or_partial_selection", () => {
    const state = { items: [{ id: "a" }, { id: "b" }], selectedIds: ["a", "x"], selectionAnchorId: null };
    expect(toggleSelectAll(state).selectedIds).toEqual(["a", "b"]);
  });

  it("toggleSelectAll_is_a_no_op_for_an_empty_list", () => {
    const empty = { items: [], selectedIds: ["x"], selectionAnchorId: "x" };
    expect(toggleSelectAll(empty)).toBe(empty);
  });
});

describe("QR-R1 request-scope transitions", () => {
  interface Scope {
    sessionId: string;
    epoch: number;
    cursor: string;
    kind: "append";
  }

  const baseState = {
    sessionId: "s1",
    requestEpoch: 2,
    inFlight: null as Scope | null,
    nextCursor: "c1" as string | null,
    paginationStatus: "has_more",
    error: null as DrivePortError | null,
    seenCursors: [] as string[],
    marker: "kept",
  };
  const buildScope = (state: typeof baseState, epoch: number, cursor: string): Scope => ({
    sessionId: state.sessionId,
    epoch,
    cursor,
    kind: "append",
  });

  it("beginAppendRequest_advances_the_epoch_and_builds_the_append_scope", () => {
    const calls: Array<[string, number, string]> = [];
    const next = beginAppendRequest(baseState, false, (state, epoch, cursor) => {
      calls.push([state.sessionId, epoch, cursor]);
      return buildScope(state, epoch, cursor);
    });
    expect(calls).toEqual([["s1", 3, "c1"]]);
    expect(next.requestEpoch).toBe(3);
    expect(next.inFlight).toEqual({ sessionId: "s1", epoch: 3, cursor: "c1", kind: "append" });
    expect(next.paginationStatus).toBe("loading_more");
    expect(next.error).toBeNull();
    expect(next.marker).toBe("kept");
  });

  it("beginAppendRequest_gates_busy_exhausted_and_wrong_status_states", () => {
    const noBuild = () => {
      throw new Error("buildScope must not run");
    };
    const busy = { ...baseState, inFlight: buildScope(baseState, 1, "c0") };
    expect(beginAppendRequest(busy, false, noBuild)).toBe(busy);
    const exhausted = { ...baseState, nextCursor: null };
    expect(beginAppendRequest(exhausted, false, noBuild)).toBe(exhausted);
    const idle = { ...baseState, paginationStatus: "idle" };
    expect(beginAppendRequest(idle, false, noBuild)).toBe(idle);
    const appendError = { ...baseState, paginationStatus: "append_error", error: portError({ retry: "manual" }) };
    expect(beginAppendRequest(appendError, false, noBuild)).toBe(appendError);
    const autoRetry = { ...baseState, paginationStatus: "append_error", error: portError({ retry: "none" }) };
    expect(beginAppendRequest(autoRetry, true, noBuild)).toBe(autoRetry);
    expect(beginAppendRequest(appendError, true, buildScope).paginationStatus).toBe("loading_more");
  });

  it("beginAppendRequest_stops_when_the_next_cursor_was_already_seen", () => {
    const state = { ...baseState, seenCursors: ["c1"] };
    const stopped = beginAppendRequest(state, false, () => {
      throw new Error("buildScope must not run");
    });
    expect(stopped).not.toBe(state);
    expect(stopped.inFlight).toBeNull();
    expect(stopped.requestEpoch).toBe(2);
    expect(stopped.nextCursor).toBeNull();
    expect(stopped.paginationStatus).toBe("stopped_duplicate_cursor");
    expect(stopped.error).toEqual({
      code: "duplicate_cursor",
      messageKey: "drive.duplicate_cursor",
      retry: "none",
    });
  });

  it("duplicateCursorError_returns_the_shared_error_shape", () => {
    expect(duplicateCursorError()).toEqual({
      code: "duplicate_cursor",
      messageKey: "drive.duplicate_cursor",
      retry: "none",
    });
  });

  it("appendSeenCursor_adds_once_and_reuses_the_same_array_otherwise", () => {
    const seen = ["a"];
    expect(appendSeenCursor(seen, "b")).toEqual(["a", "b"]);
    expect(seen).toEqual(["a"]);
    expect(appendSeenCursor(seen, "a")).toBe(seen);
    expect(appendSeenCursor(seen, undefined)).toBe(seen);
  });

  it("isDuplicateCursor_only_matches_seen_non_null_cursors", () => {
    expect(isDuplicateCursor(null, ["c1"])).toBe(false);
    expect(isDuplicateCursor("c1", ["c1"])).toBe(true);
    expect(isDuplicateCursor("c2", ["c1"])).toBe(false);
  });

  it("failedInitialRequestState_clears_rows_selection_and_cursor", () => {
    const error = portError({ code: "drive_invalid_response" });
    const state = {
      sessionId: "s1",
      items: [{ id: "a" }],
      selectedIds: ["a"],
      selectionAnchorId: "a",
      inFlight: buildScope(baseState, 1, "c0"),
      nextCursor: "c1",
      loadStatus: "loading",
      paginationStatus: "has_more",
      error: null as DrivePortError | null,
      marker: "kept",
    };
    const next = failedInitialRequestState(state, error);
    expect(next).toEqual({
      ...state,
      inFlight: null,
      items: [],
      selectedIds: [],
      selectionAnchorId: null,
      nextCursor: null,
      loadStatus: "error",
      paginationStatus: "idle",
      error,
    });
    expect(next.marker).toBe("kept");
  });

  it("failedAppendRequestState_keeps_rows_and_only_drops_the_cursor_on_reload", () => {
    const error = portError({ code: "invalid_cursor" });
    const state = {
      items: [{ id: "a" }],
      inFlight: buildScope(baseState, 3, "c1"),
      nextCursor: "c2" as string | null,
      paginationStatus: "loading_more",
      error: null as DrivePortError | null,
      loadStatus: "ready",
    };
    const appendError = failedAppendRequestState(state, error, false);
    expect(appendError.inFlight).toBeNull();
    expect(appendError.paginationStatus).toBe("append_error");
    expect(appendError.nextCursor).toBe("c2");
    expect(appendError.error).toBe(error);
    expect(appendError.items).toBe(state.items);

    const reload = failedAppendRequestState(state, error, true);
    expect(reload.paginationStatus).toBe("reload_required");
    expect(reload.nextCursor).toBeNull();
    expect(reload.error).toBe(error);
  });
});

describe("QR-R1 session-changed notice", () => {
  it("notifySessionChanged_calls_back_only_for_the_active_epoch_and_session", () => {
    const error = portError({ code: "session_changed" });
    const onSessionChanged = vi.fn();
    notifySessionChanged({ error, epoch: 2 }, 2, "s1", "s1", onSessionChanged);
    expect(onSessionChanged).toHaveBeenCalledTimes(1);
    expect(onSessionChanged).toHaveBeenCalledWith(error, "s1");

    onSessionChanged.mockClear();
    notifySessionChanged(null, 2, "s1", "s1", onSessionChanged);
    notifySessionChanged({ error, epoch: 1 }, 2, "s1", "s1", onSessionChanged);
    notifySessionChanged({ error, epoch: 2 }, 2, "s1", "s2", onSessionChanged);
    expect(onSessionChanged).not.toHaveBeenCalled();
  });

  it("useSessionChangedNotice_uses_the_current_callback_ref", () => {
    const error = portError({ code: "session_changed" });
    const first = vi.fn();
    const ref = { current: first };
    const notice = { error, epoch: 1 };
    const view = renderHook(
      ({ currentNotice, epoch, stateSessionId, expectedSessionId }) =>
        useSessionChangedNotice(currentNotice, epoch, stateSessionId, expectedSessionId, ref),
      {
        initialProps: {
          currentNotice: notice as { error: DrivePortError; epoch: number } | null,
          epoch: 2,
          stateSessionId: "s1",
          expectedSessionId: "s1",
        },
      },
    );
    expect(first).not.toHaveBeenCalled();

    view.rerender({
      currentNotice: notice,
      epoch: 1,
      stateSessionId: "s1",
      expectedSessionId: "s1",
    });
    expect(first).toHaveBeenCalledTimes(1);
    expect(first).toHaveBeenCalledWith(error, "s1");
  });
});

const rect = (top: number, bottom: number): DOMRect => ({
  top,
  bottom,
  left: 0,
  right: 0,
  width: 100,
  height: bottom - top,
  x: 0,
  y: top,
  toJSON: () => ({}),
});

describe("QR-R1 scroll sentinel", () => {
  it("watchLoadMoreSentinel_checks_on_mount_scroll_and_cleans_up", () => {
    const observe = vi.fn();
    const disconnect = vi.fn();
    class FakeResizeObserver {
      observe = observe;
      disconnect = disconnect;
      unobserve = vi.fn();
    }
    const originalObserver = globalThis.ResizeObserver;
    globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;
    const scroll = document.createElement("div");
    scroll.className = "mp-content-scroll";
    const page = document.createElement("div");
    const tail = document.createElement("div");
    page.appendChild(tail);
    scroll.appendChild(page);
    document.body.appendChild(scroll);
    onTestFinished(() => {
      globalThis.ResizeObserver = originalObserver;
      scroll.remove();
    });
    Object.defineProperty(scroll, "clientHeight", { configurable: true, value: 100 });
    scroll.getBoundingClientRect = () => rect(0, 200);
    let tailTop = 500;
    tail.getBoundingClientRect = () => rect(tailTop, tailTop + 20);

    const onLoadMore = vi.fn();
    const removeSpy = vi.spyOn(scroll, "removeEventListener");
    const cleanup = watchLoadMoreSentinel(page, tail, onLoadMore);
    expect(cleanup).not.toBeNull();
    expect(onLoadMore).not.toHaveBeenCalled();
    expect(observe).toHaveBeenCalledWith(scroll);
    expect(observe).toHaveBeenCalledWith(page);

    scroll.dispatchEvent(new Event("scroll"));
    expect(onLoadMore).not.toHaveBeenCalled();

    tailTop = 250;
    scroll.dispatchEvent(new Event("scroll"));
    expect(onLoadMore).toHaveBeenCalledTimes(1);

    cleanup?.();
    expect(removeSpy).toHaveBeenCalledWith("scroll", expect.any(Function));
    expect(disconnect).toHaveBeenCalledTimes(1);
  });

  it("watchLoadMoreSentinel_returns_null_without_scroll_or_tail", () => {
    const onLoadMore = vi.fn();
    expect(watchLoadMoreSentinel(null, null, onLoadMore)).toBeNull();
    const page = document.createElement("div");
    expect(watchLoadMoreSentinel(page, page, onLoadMore)).toBeNull();
    expect(onLoadMore).not.toHaveBeenCalled();
  });
});

describe("QR-R1 dialog helpers", () => {
  it("folderPickerLabels_maps_common_labels_and_caller_overrides", () => {
    const source = {
      rootAncestor: "全部文件",
      pickerBackLabel: "返回上级",
      pickerCurrentLocationLabel: (name: string) => `当前位置：${name}`,
      pickerLoadingLabel: "正在读取文件夹…",
      pickerEmptyLabel: "没有子文件夹",
      pickerEmptyHint: "可以直接选择当前位置。",
      pickerRetryLabel: "重试",
      pickerReloadLabel: "重新载入",
      cancelLabel: "取消",
    };
    const labels = folderPickerLabels(source, { title: "移动到", confirmLabel: "移动到此处" });
    expect(labels).toEqual({
      title: "移动到",
      rootLabel: "全部文件",
      backLabel: "返回上级",
      currentLocationLabel: source.pickerCurrentLocationLabel,
      loadingLabel: "正在读取文件夹…",
      emptyLabel: "没有子文件夹",
      emptyHint: "可以直接选择当前位置。",
      retryLabel: "重试",
      reloadLabel: "重新载入",
      confirmLabel: "移动到此处",
      cancelLabel: "取消",
    });
    expect(labels.currentLocationLabel("根目录")).toBe("当前位置：根目录");
  });

  it("batchNoticeItems_normalizes_results_and_missing_codes", () => {
    const results: BatchItemResult[] = [
      { entryId: "a", name: "A", outcome: "succeeded" },
      { entryId: "b", name: "B", outcome: "failed", code: "denied" },
      { entryId: "c", name: "C", outcome: "unknown", code: null },
    ];
    expect(batchNoticeItems(results)).toEqual([
      { entryId: "a", name: "A", outcome: "succeeded", code: null },
      { entryId: "b", name: "B", outcome: "failed", code: "denied" },
      { entryId: "c", name: "C", outcome: "unknown", code: null },
    ]);
    expect(batchNoticeItems([])).toEqual([]);
  });
});
