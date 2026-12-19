import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AccountCard, Sidebar } from "../../src/components";
import { zhCN } from "../../src/locales/zh-CN";
import { formatBytesCompact } from "../../src/features/account";

function renderQuota(storage: { usedBytes: number; totalBytes: number } | null, onOpenAccount = vi.fn(), onOpenSettings = vi.fn()) {
  return render(
    <Sidebar
      brandName="MyPikPak"
      brandLogoSrc="logo.png"
      navAriaLabel="导航"
      items={[]}
      storageQuota={<AccountCard storage={storage} storageLabel={zhCN.account.storageQuotaLabel}
        usedLabel={storage ? formatBytesCompact(storage.usedBytes) : ""}
        totalLabel={storage ? formatBytesCompact(storage.totalBytes) : ""}
        usedSuffix={zhCN.account.usedSuffix}
        settingsLabel={zhCN.account.settingsLabel}
        placeholderLabel={zhCN.account.quotaPlaceholder} cardAria={(progressLabel) => `账号与存储空间：${progressLabel}`} displayName="测试账号"
        onOpenAccount={onOpenAccount} onOpenSettings={onOpenSettings} />}
    />,
  );
}

describe("sidebar storage quota", () => {
  it("shows a muted placeholder and empty determinate track while loading", async () => {
    renderQuota(null);
    const bar = screen.getByRole("progressbar", { name: "配额暂不可用" });
    expect(screen.getByText("配额暂不可用")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "清理空间" })).not.toBeInTheDocument();
    expect(bar).toHaveAttribute("aria-valuenow", "0");
    expect(bar).toHaveAttribute("aria-valuemax", "0");
  });

  it("formats adaptive bytes, exposes byte aria values, and marks >=90% with warning signal", async () => {
    const onOpen = vi.fn();
    renderQuota({ usedBytes: 940 * 1024 ** 3, totalBytes: 1000 * 1024 ** 3 }, onOpen);
    const bar = await screen.findByRole("progressbar", { name: /已用 940 GB/ });
    expect(screen.getByRole("button", { name: /已用 940 GB \/ 1000 GB/ })).toBeInTheDocument();
    expect(bar).toHaveAttribute("aria-valuenow", String(940 * 1024 ** 3));
    expect(bar).toHaveAttribute("aria-valuemax", String(1000 * 1024 ** 3));
    expect(bar).toHaveClass("mp-sidebar-quota-track--warning");
    fireEvent.click(screen.getByRole("button", { name: /账号与存储空间/ }));
    expect(onOpen).toHaveBeenCalledWith(expect.any(HTMLElement));
    expect(screen.queryByRole("button", { name: "查看容量详情" })).toBeNull();
    expect(screen.queryByRole("button", { name: "账号" })).toBeNull();
  });

  it("keeps the normal accent signal below the warning threshold", async () => {
    renderQuota({ usedBytes: 128 * 1024 ** 3, totalBytes: 1024 * 1024 ** 3 });
    await waitFor(() => expect(screen.getByRole("progressbar", { name: /已用 128 GB/ })).toBeInTheDocument());
    expect(screen.getByRole("progressbar", { name: /已用 128 GB/ })).not.toHaveClass("mp-sidebar-quota-track--warning");
  });

  it("opens settings from the gear without opening the account card", () => {
    const onOpenAccount = vi.fn();
    const onOpenSettings = vi.fn();
    renderQuota(null, onOpenAccount, onOpenSettings);
    fireEvent.click(screen.getByRole("button", { name: "设置" }));
    expect(onOpenSettings).toHaveBeenCalledWith(expect.any(HTMLElement));
    expect(onOpenAccount).not.toHaveBeenCalled();
  });
});
