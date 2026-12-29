import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FilesBreadcrumbs } from "../../src/components/FilesBreadcrumbs";
import { zhCN } from "../../src/locales/zh-CN";
import { breadcrumbWidths } from "./breadcrumb-helpers";
import { addStylesheets } from "./stylesheet-helpers";

const path = (...names: string[]) => names.map((name, index) => ({ id: index === 0 ? null : name, name }));
const bar = (segments: ReturnType<typeof path>, onNavigate = vi.fn()) =>
  <FilesBreadcrumbs segments={segments} label="目录路径"
    foldedLabel={zhCN.files.collapsedAncestorsLabel} menuLabel={zhCN.files.collapsedMenuLabel} onNavigate={onNavigate} />;
const fold = () => screen.queryByRole("button", { name: "展开上级目录" });
const crumbs = () => within(screen.getByRole("navigation")).getAllByRole("listitem").map((item) => item.textContent);

let widths: ReturnType<typeof breadcrumbWidths> | undefined;
afterEach(() => { widths?.restore(); widths = undefined; });

it("UI-58 a path of six levels stays whole as long as it fits in its row", () => {
  widths = breadcrumbWidths({ row: 600, path: 600 });
  render(bar(path("全部文件", "一", "二", "三", "四", "五")));
  expect(fold()).toBeNull();
  expect(crumbs()).toEqual(["全部文件", "/一", "/二", "/三", "/四", "/五"]);
});

it("UI-58 a path that is too wide folds at any depth above two, and the row decides again when it is resized", () => {
  widths = breadcrumbWidths({ row: 599, path: 600 });
  const onNavigate = vi.fn();
  const view = render(bar(path("全部文件", "一", "二"), onNavigate));
  expect(crumbs()).toEqual(["一", "/二"]);
  fireEvent.click(fold()!);
  fireEvent.click(screen.getByRole("menuitem", { name: "全部文件" }));
  expect(onNavigate).toHaveBeenCalledExactlyOnceWith({ id: null, name: "全部文件" });
  act(() => widths!.resizeRow(600));
  expect(fold()).toBeNull();
  expect(crumbs()).toHaveLength(3);
  act(() => widths!.resizeRow(300));
  expect(fold()).not.toBeNull();
  // Behind another page the row has no width, which is no reason to fold or to forget the path.
  act(() => widths!.resizeRow(0));
  act(() => widths!.resizeRow(300));
  expect(fold()).not.toBeNull();
  view.rerender(bar(path("全部文件", "一")));
  expect(crumbs()).toEqual(["全部文件", "/一"]);
});

it.each([[599, "folded"], [600, "whole"]])("UI-61 / ui74 the path has no plate and is no wider than its crumbs (row of %i px, %s)", (row, state) => {
  widths = breadcrumbWidths({ row, path: 600 });
  const removeStyles = addStylesheets("components/styles/components/content.css");
  render(bar(path("全部文件", "一", "二")));
  const nav = screen.getByRole("navigation");
  const pathBox = nav.firstElementChild!;
  expect(getComputedStyle(nav).backgroundColor).toBe("rgba(0, 0, 0, 0)");
  expect(getComputedStyle(pathBox).backgroundColor).toBe("rgba(0, 0, 0, 0)");
  // Nothing of the path stands beside its box, and nothing widens it to the row.
  expect(nav.children).toHaveLength(1);
  expect(pathBox.contains(fold())).toBe(state === "folded");
  expect(pathBox).toContainElement(screen.getByRole("list"));
  expect(getComputedStyle(pathBox).flexGrow || "0").toBe("0");
  removeStyles();
});
