// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { readFile } from "node:fs/promises";
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { CollectionsPort } from "../../src/domain/collections";
import { zhCN } from "../../src/locales/zh-CN";
import { drivePort, sessionControl, sessionPort } from "./stage-i-behavior-helpers";

afterEach(cleanup);

function collectionsPort() {
  const listTree = vi.fn(async () => []);
  const port: CollectionsPort = {
    listTree,
    create: vi.fn(),
    rename: vi.fn(),
    move: vi.fn(),
    delete: vi.fn(),
    restore: vi.fn(),
    deletePreview: vi.fn(),
    listItems: vi.fn(),
    setMemberships: vi.fn(),
    removeItems: vi.fn(),
    entryMemberships: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({ entryId, collectionIds: [] }))),
  };
  return { port, listTree };
}

describe("FE-P2-03 single collection membership/quick-add owner", () => {
  it("calls collectionsPort.listTree exactly once on App mount", async () => {
    const { port, listTree } = collectionsPort();
    const control = sessionControl();
    render(
      <App
        windowLabel="workspace"
        sessionPort={sessionPort()}
        sessionControl={control}
        drivePort={drivePort()}
        collectionsPort={port}
      />,
    );
    control.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号" } });

    await waitFor(() => expect(listTree).toHaveBeenCalled());
    // Wait for the Files page's visible-entry batch, which exercises the same
    // App-owned membership state but must not re-run listTree.
    await waitFor(() => expect(port.entryMemberships).toHaveBeenCalled());
    expect(listTree).toHaveBeenCalledTimes(1);
  });
});

describe("FE-P2-05 i18n cleanup", () => {
  it("keeps shared PageHeader free of business copy and routes nav labels through shell", async () => {
    const header = await readFile("src/components/PageHeader.tsx", "utf8");
    expect(header).not.toContain("合集路径");
    expect(header).toContain("ariaLabel");

    const routes = await readFile("src/app/routes.tsx", "utf8");
    expect(routes).toContain("zhCN.shell.navPinned");
    expect(routes).toContain("zhCN.shell.navCollections");
    expect(routes).not.toContain('"已固定"');
  });

  it("exports the duplicates and collections locale namespaces", () => {
    expect(zhCN.duplicates.title).toBe("重复文件");
    expect(zhCN.duplicates.cleanupTitle(2)).toBe("将 2 个重复文件移入回收站？");
    expect(zhCN.collections.removeAction).toBe("移出合集");
    expect(zhCN.collections.addedToCollection("合集", 2)).toBe("已加入 合集 等 2 个合集");
    expect(zhCN.shell.navPinned).toBe("已固定");
    expect(zhCN.shell.navCollections).toBe("合集");
  });
});