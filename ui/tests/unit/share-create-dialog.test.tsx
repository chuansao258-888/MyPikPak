import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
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
    entryIds: ["file-a"], expectedSessionId: "session", requestId: expect.any(String), expiration: { kind: "days", days: 2 },
    requirePassword: true,
  });
});

it("rejects past dates and more than 365 dates, inclusive", () => {
  const today = todayDay(now);
  expect(asExpiration({ option: "custom", day: today - 1 }, today)).toBeNull();
  expect(asExpiration({ option: "custom", day: today }, today)).toEqual({ kind: "days", days: 1 });
  expect(asExpiration({ option: "custom", day: today + 364 }, today)).toEqual({ kind: "days", days: 365 });
  expect(asExpiration({ option: "custom", day: today + 365 }, today)).toBeNull();
});
