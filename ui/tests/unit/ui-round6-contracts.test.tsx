import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FileRow, Icon, PageHeader, SelectionActionBar } from "../../src/components";
import { TransfersPage } from "../../src/features/transfers";
import { port } from "./transfer-fixture";

it("SelectionActionBar renders icon-only labelled actions, group separators, and a danger tone", () => {
  render(<SelectionActionBar open groups={[
    [{ id: "restore", icon: <Icon name="restore" />, label: "恢复", onSelect: vi.fn() }],
    [{ id: "delete", icon: <Icon name="trash" />, label: "永久删除", tone: "danger", onSelect: vi.fn() }],
  ]} />);
  const bar = document.querySelector<HTMLElement>(".mp-selection-bar")!;
  expect(within(bar).getByRole("button", { name: "恢复" })).toHaveAttribute("title", "恢复");
  expect(within(bar).getByRole("button", { name: "恢复" })).toHaveTextContent("");
  expect(within(bar).getByRole("button", { name: "永久删除" })).toHaveClass("mp-detail-action--danger");
  expect(bar.querySelectorAll(".mp-sel-sep[aria-hidden=\"true\"]")).toHaveLength(1);
});

it("PageHeader only renders supplied meta content", () => {
  const { rerender } = render(<PageHeader title="文件" />);
  expect(document.querySelector(".mp-page-meta")).toBeNull();
  rerender(<PageHeader title="文件" meta="根目录 · 2 个项目" />);
  expect(screen.getByText("根目录 · 2 个项目")).toHaveClass("mp-page-meta");
});

it("transfers scope switch uses the established queue change handler", async () => {
  const onQueueChange = vi.fn();
  render(<TransfersPage sessionId="session-1" transferPort={port()} canUpload queueKind="download"
    onQueueChange={onQueueChange} onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);
  await screen.findByRole("group", { name: "传输队列" });
  fireEvent.click(screen.getByRole("button", { name: "本地上传" }));
  expect(onQueueChange).toHaveBeenCalledExactlyOnceWith("upload");
});

it("FileRow keeps the list star on the same name line", () => {
  render(<FileRow entry={{ id: "entry", name: "海边日记.mp4", kind: "file", category: "video", sizeLabel: "1 MB",
    modifiedLabel: "刚刚", starred: true }} selected={false} starredLabel="已加星标"
    onSelect={vi.fn()} onOpen={vi.fn()} onArrowNav={vi.fn()} />);
  const nameLine = document.querySelector(".mp-file-row-name-line")!;
  expect(nameLine).toContainElement(screen.getByText("海边日记.mp4"));
  expect(nameLine).toContainElement(screen.getByRole("img", { name: "已加星标" }));
});
