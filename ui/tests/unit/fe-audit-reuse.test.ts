import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { createElement, createRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useDismissOnOutsideClick } from "../../src/components";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { formatMediaDuration } from "../../src/domain/format";
import { parsePortError } from "../../src/domain/portError";
import type { DriveEntry } from "../../src/domain/drive";
import { hasCapability } from "../../src/ipc/client";
import { createSyntheticCollections } from "../../preview/scenarios/collections";

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("FE-REUSE-01 parsePortError", () => {
  const fallback = { code: "fallback_code", messageKey: "fallback.message" };

  it("keeps structured errors and operation ids", () => {
    expect(parsePortError(
      { code: "session_changed", messageKey: "auth.session_changed", retry: "none", operationId: "op-1" },
      fallback,
    )).toEqual({
      code: "session_changed",
      messageKey: "auth.session_changed",
      retry: "none",
      operationId: "op-1",
    });
  });

  it("fills partial objects from the fallback", () => {
    expect(parsePortError({ code: "drive_not_found" }, fallback)).toEqual({
      code: "drive_not_found",
      messageKey: "fallback.message",
      retry: "manual",
    });
    expect(parsePortError({}, { ...fallback, retry: "none" })).toEqual({
      code: "fallback_code",
      messageKey: "fallback.message",
      retry: "none",
    });
    expect(parsePortError({ code: "", messageKey: "", retry: "bogus" }, fallback)).toEqual({
      code: "fallback_code",
      messageKey: "fallback.message",
      retry: "manual",
    });
  });

  it("uses the fallback for Error instances and unknown values", () => {
    expect(parsePortError(new Error("boom"), fallback)).toEqual({
      code: "fallback_code",
      messageKey: "fallback.message",
      retry: "manual",
    });
    for (const value of [null, undefined, 42, "boom", []]) {
      expect(parsePortError(value, fallback)).toEqual({
        code: "fallback_code",
        messageKey: "fallback.message",
        retry: "manual",
      });
    }
  });
});

describe("FE-REUSE-02 formatMediaDuration", () => {
  it("formats zero, sub-minute, minute, and hour durations", () => {
    expect(formatMediaDuration(0)).toBe("0:00");
    expect(formatMediaDuration(5_000)).toBe("0:05");
    expect(formatMediaDuration(65_000)).toBe("1:05");
    expect(formatMediaDuration(3_600_000)).toBe("1:00:00");
    expect(formatMediaDuration(3_723_000)).toBe("1:02:03");
  });

  it("honors an explicit hours mode and handles non-finite input", () => {
    expect(formatMediaDuration(3_600_000, { hours: false })).toBe("60:00");
    expect(formatMediaDuration(65_000, { hours: true })).toBe("0:01:05");
    expect(formatMediaDuration(Number.NaN)).toBe("0:00");
  });
});

describe("FE-REUSE-03 useDismissOnOutsideClick", () => {
  it("dismisses on outside pointerdown and Escape but ignores inside targets", () => {
    const inside = document.createElement("div");
    const outside = document.createElement("div");
    document.body.append(inside, outside);
    const onDismiss = vi.fn();
    const { rerender } = renderHook(
      ({ open }: { open: boolean }) => useDismissOnOutsideClick({
        open,
        refs: [{ current: inside }],
        onDismiss,
      }),
      { initialProps: { open: true } },
    );

    fireEvent.pointerDown(inside);
    expect(onDismiss).not.toHaveBeenCalled();

    fireEvent.pointerDown(outside);
    expect(onDismiss).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(document, { key: "Escape" });
    expect(onDismiss).toHaveBeenCalledTimes(2);

    rerender({ open: false });
    fireEvent.pointerDown(outside);
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onDismiss).toHaveBeenCalledTimes(2);

    inside.remove();
    outside.remove();
  });
});

describe("FE-REUSE-05 hasCapability", () => {
  it("requires both a matching operation id and enabled === true", () => {
    const capabilities = {
      operations: [
        { operationId: "drive.list.children", enabled: true },
        { operationId: "share.revoke", enabled: false },
      ],
    };
    expect(hasCapability(capabilities, "drive.list.children")).toBe(true);
    expect(hasCapability(capabilities, "share.revoke")).toBe(false);
    expect(hasCapability(capabilities, "missing.operation")).toBe(false);
  });
});

const file = (id: string, name: string): DriveEntry => ({
  id,
  name,
  kind: "file",
  category: "doc",
  sizeBytes: 10,
  modifiedAt: null,
  starred: false,
});

const folder = (id: string, name: string): DriveEntry => ({
  id,
  name,
  kind: "folder",
  category: "folder",
  sizeBytes: null,
  modifiedAt: null,
  starred: false,
});

async function collectionWith(entries: DriveEntry[]) {
  const byId = new Map(entries.map((entry) => [entry.id, entry]));
  const fake = createSyntheticCollections(() => "account", (_account, id) => byId.get(id) ?? null);
  const root = await fake.port.create({ expectedSessionId: "s", name: "合集" });
  await fake.port.setMemberships({
    expectedSessionId: "s",
    entryIds: entries.map((entry) => entry.id),
    addCollectionIds: [root.collectionId],
    removeCollectionIds: [],
  });
  return fake;
}

async function openCollection(name = "合集") {
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name }));
}

describe("FE-REUSE-06 CollectionsPage interaction", () => {
  it("does not remove entries on Delete while inside a subfolder", async () => {
    const subfolder = folder("travel", "旅行");
    const inner = file("inner", "内部文件");
    const fake = await collectionWith([subfolder]);
    const removeSpy = vi.spyOn(fake.port, "removeItems");

    render(createElement(CollectionsPage, {
      port: fake.port,
      sessionId: "s",
      drivePort: {},
      onPublishFeedback: () => undefined,
      folderListing: {
        entries: [inner],
        pageRef: createRef<HTMLDivElement>(),
        tailRef: createRef<HTMLDivElement>(),
        onNavigate: () => undefined,
        loadStatus: "ready",
        paginationStatus: "exhausted",
      },
    }));

    await openCollection();
    fireEvent.doubleClick(await screen.findByRole("option", { name: /旅行/ }));

    const innerOption = await screen.findByRole("option", { name: /内部文件/ });
    // The rows paint before the route effect clears the old selection; flush it before clicking.
    await act(async () => {});
    fireEvent.click(innerOption);
    await waitFor(() => expect(innerOption).toHaveAttribute("aria-selected", "true"));

    fireEvent.keyDown(document.querySelector(".mp-collections")!, { key: "Delete" });

    expect(removeSpy).not.toHaveBeenCalled();
  });

  it("selects the Shift+Click range over the visible list", async () => {
    const fake = await collectionWith([file("a", "文件 A"), file("b", "文件 B"), file("c", "文件 C")]);
    render(createElement(CollectionsPage, {
      port: fake.port,
      sessionId: "s",
      drivePort: {},
      onPublishFeedback: () => undefined,
    }));

    await openCollection();
    fireEvent.click(await screen.findByRole("button", { name: "列表视图" }));
    const listPanel = await waitFor(() => {
      const panel = document.querySelector<HTMLElement>(".mp-list-panel");
      expect(panel).not.toBeNull();
      return panel!;
    });
    await waitFor(() => expect(within(listPanel).getAllByRole("option")).toHaveLength(3));

    const options = within(listPanel).getAllByRole("option");
    fireEvent.click(options[0]!);
    fireEvent.click(options[2]!, { shiftKey: true });

    await waitFor(() => {
      expect(within(listPanel).getAllByRole("option").map((option) => option.getAttribute("aria-selected"))).toEqual([
        "true",
        "true",
        "true",
      ]);
    });
  });
});