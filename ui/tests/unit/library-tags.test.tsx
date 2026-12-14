// @vitest-environment jsdom
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TagEditor, collapseTagCount } from "../../src/features/library/components/TagEditor";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import type { LibraryEntityRef, LibraryFacetValue, LibraryWorkDetail } from "../../src/domain/library";

const tags = (values: string[]): LibraryEntityRef[] => values.map((name, index) => ({ entityId: 501 + index, name, avatarEntryId: null }));
const suggestions: LibraryFacetValue[] = [
  { entityId: 501, name: "中文字幕", count: 10, avatarEntryId: null },
  { entityId: 502, name: "中出し", count: 4, avatarEntryId: null },
];

const detail = (list: LibraryEntityRef[]): LibraryWorkDetail => ({
  folderId: "work-1", code: "ABP-123", manualCode: null, title: "示例", originalTitle: null,
  releaseDate: "2026-10-14", runtimeMin: 128, rating: 4.5, plot: "简介", source: "dmm", state: "scraped",
  actors: [], directors: [], tags: list,
  series: null, studio: null, label: null,
});

const originalTop = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetTop");
const originalHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");

function mockRows() {
  Object.defineProperty(HTMLElement.prototype, "offsetTop", {
    configurable: true,
    get() {
      const index = (this as HTMLElement).getAttribute("data-tag-index");
      return index === null ? 0 : Math.floor(Number(index) / 4) * 30;
    },
  });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, get: () => 26 });
}

afterEach(() => {
  if (originalTop) Object.defineProperty(HTMLElement.prototype, "offsetTop", originalTop);
  else delete (HTMLElement.prototype as Partial<{ offsetTop: number }>).offsetTop;
  if (originalHeight) Object.defineProperty(HTMLElement.prototype, "offsetHeight", originalHeight);
  else delete (HTMLElement.prototype as Partial<{ offsetHeight: number }>).offsetHeight;
});

describe("LIB-B20 tag editing", () => {
  it("lib_b20_collapses_to_two_rows_with_more_and_add", () => {
    expect(collapseTagCount([0, 0, 0, 0, 30, 30, 30, 30, 60, 60, 60, 60], 26)).toEqual({ visible: 6, hidden: 6 });
    mockRows();
    const view = render(<TagEditor tags={tags(Array.from({ length: 12 }, (_, index) => `T${index}`))}
      suggestions={[]} onAdd={vi.fn()} onRemove={vi.fn()} onOpenTag={vi.fn()} />);
    expect(screen.getByRole("button", { name: /显示其余 6 个标签/ })).toBeTruthy();
    expect(view.container.querySelectorAll("[data-tag-index]:not([hidden])")).toHaveLength(6);
    expect(screen.getByRole("button", { name: "添加标签" })).toBeTruthy();
  });

  it("lib_b20_expand_on_more_or_focus", () => {
    mockRows();
    const view = render(<TagEditor tags={tags(Array.from({ length: 12 }, (_, index) => `T${index}`))}
      suggestions={[]} onAdd={vi.fn()} onRemove={vi.fn()} onOpenTag={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: /显示其余 6 个标签/ }));
    expect(view.container.querySelectorAll("[data-tag-index]:not([hidden])")).toHaveLength(12);
    expect(screen.getByRole("button", { name: "收起" })).toBeTruthy();
    view.unmount();

    const second = render(<TagEditor tags={tags(Array.from({ length: 12 }, (_, index) => `T${index}`))}
      suggestions={[]} onAdd={vi.fn()} onRemove={vi.fn()} onOpenTag={vi.fn()} />);
    fireEvent.focus(screen.getByRole("button", { name: /显示其余 6 个标签/ }));
    expect(second.container.querySelectorAll("[data-tag-index]:not([hidden])")).toHaveLength(12);
  });

  it("lib_b20_order_is_insertion_order", async () => {
    const tagsEdit = vi.fn(async () => ({ tags: [], opIds: [] }));
    render(<MetadataSection detail={detail(tags(["剧情", "4K"]))} subtitleCount={0} subtitleNames={[]} thumbnailUrls={new Map()} tagOptions={[]}
      port={{ tagsEdit }} sessionId="s" onOpenEntity={vi.fn()} onOpenTag={vi.fn()} onOpenWorks={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "添加标签" }));
    const input = screen.getByRole("textbox", { name: "输入标签名" });
    fireEvent.change(input, { target: { value: "新标签" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(tagsEdit).toHaveBeenCalled());
    const names = [...document.querySelectorAll(".mp-lib-tag-name")].map((node) => node.textContent);
    expect(names).toEqual(["剧情", "4K", "新标签"]);
  });

  it("lib_b20_remove_tag_optimistic_and_rollback", async () => {
    let reject: (error: Error) => void = () => undefined;
    const tagsEdit = vi.fn(() => new Promise<never>((_, fail) => { reject = fail; }));
    render(<MetadataSection detail={detail(tags(["剧情", "4K"]))} subtitleCount={0} subtitleNames={[]} thumbnailUrls={new Map()} tagOptions={[]}
      port={{ tagsEdit }} sessionId="s" onOpenEntity={vi.fn()} onOpenTag={vi.fn()} onOpenWorks={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "删除标签 剧情" }));
    expect(screen.queryByRole("button", { name: "剧情" })).toBeNull();
    await act(async () => { reject(new Error("fail")); });
    await waitFor(() => expect(screen.getByRole("button", { name: "剧情" })).toBeTruthy());
    expect(screen.getByRole("alert").textContent).toContain("标签保存失败");
  });

  it("lib_b20_tag_editor_keyboard", () => {
    const onAdd = vi.fn();
    render(<TagEditor tags={[]} suggestions={suggestions} onAdd={onAdd} onRemove={vi.fn()} onOpenTag={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "添加标签" }));
    const input = screen.getByRole("textbox", { name: "输入标签名" });
    fireEvent.change(input, { target: { value: "中" } });
    fireEvent.keyDown(input, { key: "ArrowDown" });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onAdd).toHaveBeenCalledWith("中出し");

    fireEvent.click(screen.getByRole("button", { name: "添加标签" }));
    const again = screen.getByRole("textbox", { name: "输入标签名" });
    fireEvent.change(again, { target: { value: "特殊" } });
    fireEvent.keyDown(again, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: "输入标签名" })).toBeNull();
  });
});