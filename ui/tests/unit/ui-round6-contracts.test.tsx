import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FileRow, Icon, PageHeader, SelectionActionBar } from "../../src/components";
import { TransferSegments, TransfersPage } from "../../src/features/transfers";
import { port } from "./transfer-fixture";

it("SelectionActionBar renders icon-only labelled actions, group separators, and a danger tone", () => {
  render(<SelectionActionBar menuLabel="所选项操作" open groups={[
    [{ id: "restore", icon: <Icon name="restore" />, label: "恢复", onSelect: vi.fn() }],
    [{ id: "delete", icon: <Icon name="trash" />, label: "永久删除", tone: "danger", onSelect: vi.fn() }],
  ]} />);
  const bar = document.querySelector<HTMLElement>(".mp-selection-bar")!;
  expect(within(bar).getByRole("button", { name: "恢复" })).toHaveAttribute("title", "恢复");
  expect(within(bar).getByRole("button", { name: "恢复" })).toHaveTextContent("");
  expect(within(bar).getByRole("button", { name: "永久删除" })).toHaveClass("mp-detail-action--danger");
  expect(bar.querySelectorAll(".mp-sel-sep[aria-hidden=\"true\"]")).toHaveLength(1);
});

it("UI-11 SelectionActionBar portals to .mp-shell out of glass content panels", () => {
  render(
    <div className="mp-shell">
      <main className="mp-content-panel" data-testid="panel">
        <SelectionActionBar menuLabel="所选项操作" open groups={[[{ id: "a", icon: <Icon name="star" />, label: "星标", onSelect: vi.fn() }]]} />
      </main>
    </div>,
  );
  const shell = document.querySelector<HTMLElement>(".mp-shell")!;
  const panel = screen.getByTestId("panel");
  const bar = document.querySelector<HTMLElement>(".mp-selection-bar")!;
  expect(bar.parentElement).toBe(shell);
  expect(panel.contains(bar)).toBe(false);
});

it("PageHeader only renders supplied meta content", () => {
  const { rerender } = render(<PageHeader title="文件" />);
  expect(document.querySelector(".mp-page-meta")).toBeNull();
  rerender(<PageHeader title="文件" meta="根目录 · 2 个项目" />);
  expect(screen.getByText("根目录 · 2 个项目")).toHaveClass("mp-page-meta");
});

it("transfers scope switch reports the chosen segment", async () => {
  const onChange = vi.fn();
  render(<TransfersPage sessionId="session-1" transferPort={port()} canUpload queueKind="download"
    segments={<TransferSegments segments={["download", "upload", "cloud"]} value="download" onChange={onChange} />} onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);
  await screen.findByRole("group", { name: "传输队列" });
  fireEvent.click(screen.getByRole("button", { name: "本地上传" }));
  expect(onChange).toHaveBeenCalledExactlyOnceWith("upload");
});

it("FileRow keeps the list star on the same name line", () => {
  render(<FileRow entry={{ id: "entry", name: "海边日记.mp4", kind: "file", category: "video", sizeLabel: "1 MB",
    modifiedLabel: "刚刚", starred: true }} selected={false} starredLabel="已加星标"
    onSelect={vi.fn()} onOpen={vi.fn()} onArrowNav={vi.fn()} />);
  const nameLine = document.querySelector(".mp-file-row-name-line")!;
  expect(nameLine).toContainElement(screen.getByText("海边日记.mp4"));
  expect(nameLine).toContainElement(screen.getByRole("img", { name: "已加星标" }));
});

it("UI-1 upload confirm dialog header and body share the dialog's one padding", async () => {
  const fs = await import("node:fs");
  const path = await import("node:path");
  const dialogCss = fs.readFileSync(path.resolve(__dirname, "../../src/components/styles/components/dialog.css"), "utf8");
  const uploadSource = fs.readFileSync(path.resolve(__dirname, "../../src/features/uploads/dialogs/UploadConfirmDialog.tsx"), "utf8");
  // UI-33: header, body and footer all align to the shared 20 px inset; the upload dialog uses the body slot.
  expect(dialogCss).toMatch(/\.mp-dialog-header--slots\s*\{[^}]*padding:\s*0 var\(--space-20\)/);
  expect(dialogCss).toMatch(/\.mp-dialog-body\s*\{[^}]*padding:\s*var\(--space-16\) var\(--space-20\) var\(--space-18\)/);
  expect(uploadSource).toContain('className="mp-dialog-body"');
  expect(dialogCss).not.toMatch(/\.mp-upload-confirm\s*>\s*\.mp-dialog-header\s*\{[^}]*padding-inline:\s*0/);
});
