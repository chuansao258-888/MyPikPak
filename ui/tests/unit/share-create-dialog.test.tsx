import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { DriveEntry } from "../../src/features/files";
import { ShareCreateDialog } from "../../src/features/shares";
import { asExpiration, todayDay } from "../../src/features/shares/components/ExpirationField";
import { detail, file, now, sharePort } from "./share-fixture";

it("exposes four presets and forwards an inclusive custom date with explicit password", async () => {
  const create = vi.fn().mockResolvedValue({ ...detail, clipboardCopied: true });
  render(<ShareCreateDialog entries={[file]} sessionId="session" port={sharePort({ create })} now={now}
    onClose={vi.fn()} onChanged={vi.fn()} onSessionChanged={vi.fn()} />);
  const select = screen.getByLabelText("有效期");
  expect(select).toHaveAttribute("role", "combobox");
  expect(select).toHaveTextContent("永久有效");
  fireEvent.click(select);
  expect(screen.getAllByRole("option").map((option) => option.textContent)).toEqual(["永久有效", "7天", "14天", "30天", "自定义日期"]);
  fireEvent.click(screen.getByRole("option", { name: "自定义日期" }));
  expect(screen.getByRole("button", { name: "2026年11月22日" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "创建分享" })).toBeDisabled();
  fireEvent.click(screen.getByRole("button", { name: "2026年11月24日" }));
  fireEvent.click(screen.getByRole("switch", { name: "密码" }));
  expect(screen.getByText("访问此分享需要密码")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "创建分享" }));
  const success = await screen.findByRole("dialog", { name: "分享链接创建成功" });
  expect(within(success).getByText("2026年11月24日")).toBeVisible();
  expect(create).toHaveBeenCalledWith({
    entryIds: ["file-a"], expectedSessionId: "session", requestId: expect.any(String),
    expiration: { kind: "custom", date: { year: 2026, month: 11, day: 24 } },
    requirePassword: true,
  });
});

it("LC-8 keeps the size the card showed when the create answer has none", async () => {
  const create = vi.fn().mockResolvedValue({ ...detail, record: { ...detail.record, sizeBytes: null }, clipboardCopied: true });
  const openCard = (entries: DriveEntry[]) => render(<ShareCreateDialog entries={entries} sessionId="session" port={sharePort({ create })} now={now}
    onClose={vi.fn()} onChanged={vi.fn()} onSessionChanged={vi.fn()} />);
  const summary = () => document.querySelector(".mp-share-summary p")!.textContent;

  const single = openCard([file]);
  expect(summary()).toBe("1.0 KB");
  fireEvent.click(screen.getByRole("button", { name: "创建分享" }));
  await screen.findByRole("dialog", { name: "分享链接创建成功" });
  expect(summary()).toBe("1.0 KB");
  single.unmount();

  // Several items showed their count, not a size: that stays too.
  openCard([file, { ...file, id: "file-b" }]);
  const before = summary();
  fireEvent.click(screen.getByRole("button", { name: "创建分享" }));
  await screen.findByRole("dialog", { name: "分享链接创建成功" });
  expect(summary()).toBe(before);
});

it("LC-8 prefers the size the server reports", async () => {
  const create = vi.fn().mockResolvedValue({ ...detail, record: { ...detail.record, sizeBytes: 2048 }, clipboardCopied: true });
  render(<ShareCreateDialog entries={[file]} sessionId="session" port={sharePort({ create })} now={now}
    onClose={vi.fn()} onChanged={vi.fn()} onSessionChanged={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "创建分享" }));
  await screen.findByRole("dialog", { name: "分享链接创建成功" });
  expect(document.querySelector(".mp-share-summary p")).toHaveTextContent("2.0 KB");
});

it("UI-33 a folder without a known size shows no size in the share dialog (never 0 B)", async () => {
  const create = vi.fn().mockResolvedValue({ ...detail, record: { ...detail.record, sizeBytes: 0 }, clipboardCopied: true });
  const folder: DriveEntry = { ...file, id: "dir-a", name: "旅行照片", kind: "folder", category: "folder", sizeBytes: null };
  render(<ShareCreateDialog entries={[folder]} sessionId="session" port={sharePort({ create })} now={now}
    onClose={vi.fn()} onChanged={vi.fn()} onSessionChanged={vi.fn()} />);
  expect(document.querySelector(".mp-share-summary p")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "创建分享" }));
  await screen.findByRole("dialog", { name: "分享链接创建成功" });
  expect(document.querySelector(".mp-share-summary p")).toBeNull();
  expect(document.querySelector(".mp-share-summary")?.textContent).not.toContain("0 B");
});

it("maps forever, presets, and custom dates and rejects past dates", () => {
  const today = todayDay(now);
  expect(asExpiration({ option: "forever", day: null }, today)).toEqual({ kind: "forever" });
  expect(asExpiration({ option: "7", day: null }, today)).toEqual({ kind: "preset", days: "seven" });
  expect(asExpiration({ option: "14", day: null }, today)).toEqual({ kind: "preset", days: "fourteen" });
  expect(asExpiration({ option: "30", day: null }, today)).toEqual({ kind: "preset", days: "thirty" });
  expect(asExpiration({ option: "custom", day: null }, today)).toBeNull();
  expect(asExpiration({ option: "custom", day: today - 1 }, today)).toBeNull();
  expect(asExpiration({ option: "custom", day: today }, today)).toEqual({
    kind: "custom", date: { year: 2026, month: 11, day: 23 },
  });
  expect(asExpiration({ option: "custom", day: today + 365 }, today)).toEqual({
    kind: "custom", date: { year: 2027, month: 11, day: 23 },
  });
});
