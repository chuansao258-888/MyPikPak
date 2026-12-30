import fs from "node:fs";
import path from "node:path";
import { expect, type Page } from "@playwright/test";
import { openLibraryImport, showCollectionTreeIfNeeded } from "./library";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../../.local/runs/lc15/shots-r7");

/** A picture for the review: never inside the fade of a menu, a dialog or the selection bar. */
export async function shoot(page: Page, name: string) {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
  await page.evaluate(async () => {
    const layers = document.querySelectorAll('[role="menu"], [role="dialog"], .mp-dialog-mask, .mp-selection-bar');
    await Promise.all([...layers].flatMap((layer) => layer.getAnimations()).map((animation) => animation.finished.catch(() => undefined)));
  });
  await page.screenshot({ path: path.join(SHOTS_DIR, name), animations: "disabled" });
}

/** Every page of the workspace, opened by mouse as the user does (live-check round 015, LC-47 and LC-48). */
export interface WorkspacePage {
  name: string;
  open: (page: Page, width: number) => Promise<void>;
  /** The page offers 全选: Ctrl+A follows that button. */
  multiSelect?: boolean;
}

export async function signInAt(page: Page, width: number, scenario: string, extra = "") {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

export const openNav = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name, exact: true }).click();

const heading = (page: Page, name: string) => expect(page.getByRole("heading", { name, exact: true })).toBeVisible();

async function openFromNav(page: Page, width: number, scenario: string, name: string, extra = "") {
  await signInAt(page, width, scenario, extra);
  await openNav(page, name);
  await heading(page, name);
  // The stand-in of a page that still loads has the same title; it gives way to the page itself.
  await expect(page.locator("[data-page-shell]:visible")).toHaveCount(0);
}

async function openUploads(page: Page, width: number) {
  await openFromNav(page, width, "m5a-uploads", "传输");
  await page.locator(".mp-transfer-scope").getByRole("button", { name: "本地上传", exact: true }).click();
}

async function openLibrarySegment(page: Page, width: number, segment: string) {
  await openFromNav(page, width, "library", "影库");
  await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: segment, exact: true }).click();
}

async function openFiles(page: Page, width: number) {
  await signInAt(page, width, "m7a");
  await expect(page.locator(".mp-main-col [data-entry-id]").first()).toBeVisible();
}

/** Puts 40 works into the open 影库. */
export async function importDemoWorks(page: Page, width: number) {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-wall .mp-work-poster-card").first()).toBeVisible();
}

/** 影库 with 40 works in it; the `library` scenario itself starts empty. */
async function openFilledLibrary(page: Page, width: number, segment?: string) {
  await openFromNav(page, width, "library", "影库");
  await importDemoWorks(page, width);
  if (segment) await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: segment, exact: true }).click();
}

export async function openSearch(page: Page, width: number) {
  await signInAt(page, width, "m7a");
  const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await field.fill("海边");
  await field.press("Enter");
  await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
  await expect(page.locator(".mp-search-results [data-entry-id]").first()).toBeVisible();
}

export async function openPinned(page: Page, width: number) {
  await signInAt(page, width, "m5b");
  for (const index of [0, 1]) {
    await page.getByRole("option").nth(index).click({ button: "right" });
    await page.getByRole("menuitem", { name: "固定", exact: true }).click();
  }
  await openNav(page, "已固定");
  await expect(page.getByRole("region", { name: "已固定" }).getByRole("option")).toHaveCount(2);
}

export const WORKSPACE_PAGES: readonly WorkspacePage[] = [
  { name: "files-grid", multiSelect: true, open: openFiles },
  { name: "files-list", multiSelect: true, open: async (page, width) => {
    await openFiles(page, width);
    await page.getByRole("button", { name: "列表视图" }).click();
  } },
  { name: "files-error", open: async (page, width) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.goto("/?scenario=root-fail-once&chrome=hidden&delayMs=0", { timeout: 15_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.locator(".mp-main-col").getByRole("button", { name: "重试" }).first()).toBeVisible();
  } },
  { name: "recent", multiSelect: true, open: (page, width) => openFromNav(page, width, "m7a", "最近添加") },
  { name: "starred", multiSelect: true, open: (page, width) => openFromNav(page, width, "m7a", "已加星标") },
  { name: "pinned", multiSelect: true, open: openPinned },
  { name: "search", multiSelect: true, open: openSearch },
  { name: "transfers-download", multiSelect: true, open: (page, width) => openFromNav(page, width, "transfer-mixed", "传输") },
  { name: "transfers-upload", open: openUploads },
  { name: "transfers-empty", open: (page, width) => openFromNav(page, width, "m7a", "传输") },
  { name: "cloud", open: openCloud },
  { name: "shares", multiSelect: true, open: async (page, width) => {
    await openFromNav(page, width, "share-lifecycle", "我的分享", "&shareMode=");
    await expect(page.getByRole("table", { name: "分享列表" })).toBeVisible();
  } },
  { name: "history", multiSelect: true, open: async (page, width) => {
    await openFromNav(page, width, "history-list", "播放历史");
    await expect(page.locator(".mp-history-row").first()).toBeVisible();
  } },
  { name: "trash", multiSelect: true, open: async (page, width) => {
    await openFromNav(page, width, "m4-writes", "回收站");
    await expect(page.getByRole("option").first()).toBeVisible();
  } },
  { name: "library-empty", open: (page, width) => openFromNav(page, width, "library", "影库") },
  { name: "library-works", open: openFilledLibrary },
  { name: "library-tags", open: (page, width) => openFilledLibrary(page, width, "标签") },
  { name: "library-series", open: (page, width) => openFilledLibrary(page, width, "系列") },
  { name: "library-actors", open: (page, width) => openFilledLibrary(page, width, "演员") },
  { name: "library-studios", open: (page, width) => openFilledLibrary(page, width, "厂商") },
  { name: "collections", open: async (page, width) => {
    await openLibrarySegment(page, width, "片单");
    await showCollectionTreeIfNeeded(page, width);
    await expect(page.getByRole("region", { name: "片单树" })).toBeVisible();
  } },
  { name: "duplicates", open: async (page, width) => {
    await signInAt(page, width, "duplicates");
    await page.getByRole("option", { name: /旅行照片/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click();
    await expect(page.getByText("旅行原片.jpg", { exact: true })).toBeVisible();
  } },
  { name: "archive", open: async (page, width) => {
    await signInAt(page, width, "m5b");
    await page.getByRole("option", { name: /配乐参考\.zip/ }).dblclick();
    await expect(page.getByText("在线解压 · 压缩包预览", { exact: true })).toBeVisible();
  } },
  { name: "external-share", open: async (page, width) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=share-external&chrome=hidden&shareMode=files", { timeout: 15_000 });
    await expect(page.getByText("分享链接 · 预览，不会自动转存")).toBeVisible();
  } },
];

async function openCloud(page: Page, width: number) {
  await signInAt(page, width, "m5b");
  await page.getByRole("button", { name: /云下载，\d+ 个活动任务/ }).hover();
  await page.getByRole("region", { name: "传输摘要" }).getByRole("button", { name: "完整传输", exact: true }).click();
  await heading(page, "传输");
}
