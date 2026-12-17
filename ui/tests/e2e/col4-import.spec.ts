import { expect, test } from "@playwright/test";
import path from "node:path";
import { open } from "./fe01-geometry-helpers";

for (const width of [1440, 980]) {
  test(`COL-4 import a root item and a nested item at ${width}px`, async ({ page }) => {
    await open(page, width, width === 980 ? 700 : 900, "col3-cinema");
    // The Files grid is virtualised, so its option count depends on the width; wait for the page instead.
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    // ca6bbf7d (v0.6.1-beta.1): collection cards open on double-click; a single click selects.
    // CONS-R14/LUB-CR-10: the selection half is asserted (see also col3-cinema.spec.ts).
    const importCard = page.getByRole("button", { name: /^私人影库 合集/ });
    await importCard.click();
    await expect(importCard).toHaveAttribute("aria-selected", "true");
    await importCard.dblclick();
    await expect(page.getByRole("heading", { name: "私人影库", exact: true })).toBeVisible();
    const headerCount = page.locator(".mp-cinema-meta");
    const countBefore = Number((await headerCount.innerText()).match(/\d+/)?.[0]);
    await page.locator(".mp-collection-import-trigger").click();
    const dialog = page.getByRole("dialog", { name: "导入到「私人影库」" });
    await expect(dialog).toBeVisible();
    const rootFile = dialog.getByRole("option", { name: /2026 夏季归档/ });
    await rootFile.getByRole("button", { name: /选择/ }).click();
    const memberFolder = dialog.getByRole("option", { name: /普通资料夹/ });
    await expect(memberFolder).not.toHaveAttribute("aria-disabled", "true");
    await memberFolder.getByRole("button", { name: "进入 普通资料夹" }).click();
    // CONS-R14: rows select on click; a folder drills in on double-click.
    await dialog.getByRole("option", { name: /嵌套资料夹/ }).dblclick();
    await dialog.getByRole("option", { name: /笔记\.txt/ }).getByRole("button", { name: /选择/ }).click();
    await dialog.getByRole("button", { name: "导入 2 项" }).click();
    await expect(dialog).toBeHidden();
    await page.getByRole("button", { name: "列表视图" }).click();
    await expect.poll(async () => Number((await headerCount.innerText()).match(/\d+/)?.[0])).toBe(countBefore + 2);
    const collectionFilter = page.getByRole("textbox", { name: "在合集中筛选" });
    await collectionFilter.fill("2026 夏季归档");
    await expect(page.getByRole("option", { name: /2026 夏季归档/ })).toBeVisible();
    await collectionFilter.fill("笔记.txt");
    await expect(page.getByRole("option", { name: /笔记\.txt/ })).toBeVisible();
  });
}

for (const width of [1440, 980]) {
  test(`mounts the actual import dialog for a ${width}px visual capture`, async ({ page }) => {
    const importModulePath = `/@fs/${path.resolve(import.meta.dirname, "../../src/features/collections/components/import/CollectionImportDialog.tsx").replaceAll("\\", "/")}`;
    const labelsModulePath = `/@fs/${path.resolve(import.meta.dirname, "../../src/locales/zh-CN/index.ts").replaceAll("\\", "/")}`;
    await open(page, width, width === 980 ? 700 : 900, "col3-cinema");
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    // ca6bbf7d (v0.6.1-beta.1): collection cards open on double-click; a single click selects.
    await page.getByRole("button", { name: /^私人影库 合集/ }).dblclick();
    await expect(page.getByRole("heading", { name: "私人影库", exact: true })).toBeVisible();
    await page.evaluate(async ({ importModulePath, labelsModulePath }) => {
      const moduleGraph = await fetch("/main.tsx").then((response) => response.text());
      const reactUrl = moduleGraph.match(/from "([^"]*react\.js\?v=[^"]+)"/)?.[1];
      const clientUrl = moduleGraph.match(/from "([^"]*react-dom_client\.js\?v=[^"]+)"/)?.[1];
      if (!reactUrl || !clientUrl) throw new Error("Vite React entrypoints were not found");
      const reactModule = await import(reactUrl);
      const clientModule = await import(clientUrl);
      const react = reactModule.default ?? reactModule;
      const client = clientModule.default ?? clientModule;
      const { CollectionImportDialog } = await import(importModulePath);
      const { zhCN } = await import(labelsModulePath);
      const root = document.createElement("div"); root.id = "col4-visual-root"; document.body.append(root);
      const sample = (id: string, name: string, kind: "folder" | "file", category: "folder" | "video") => ({ id, name, kind, category, sizeBytes: kind === "file" ? 14_200_000_000 : null, modifiedAt: null, starred: false, member: false });
      const rows = [sample("work", "王家卫", "folder", "folder"), sample("member", "重庆森林 (1994)", "folder", "folder"), sample("film", "2046 导演剪辑版.mkv", "file", "video"), sample("member-file", "东邪西毒 终极版.mkv", "file", "video")];
      const browser = { path: [{ id: null, name: "全部文件" }, { id: "movie", name: "电影" }, { id: "director", name: "王家卫" }], rows: rows.map((row, index) => ({ ...row, member: index === 1 || index === 3 })), selected: new Map([["work", rows[0]]]), nextCursor: null, loadStatus: "ready", appendStatus: "exhausted", notice: "", focusId: "work", scopeKey: "visual", setNotice() {}, setFocusId() {}, loadMore() {}, toggle() {}, enter() {}, back() {}, reset() {}, retry() {}, selectedParent() { return null; } };
      client.createRoot(root).render(react.createElement(CollectionImportDialog, { open: true, collectionName: "私人影库", browser, originElement: null, onClose() {}, onConfirm() {}, labels: zhCN.shell.import }));
    }, { importModulePath, labelsModulePath });
    const dialog = page.getByRole("dialog", { name: "导入到「私人影库」" });
    await expect(dialog).toBeVisible();
    await page.waitForTimeout(250);
    await page.screenshot({ path: path.resolve(import.meta.dirname, "../../../.shots", `${width}-dialog-actual.png`) });
  });
}
