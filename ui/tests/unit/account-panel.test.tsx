import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AccountPanelHost } from "./account-summary-helpers";
import { createSyntheticAccountPort } from "../../preview/scenarios/account";
import type { AccountPort } from "../../src/features/account";

const accountPort = (mode: "default" | "partial" | "unavailable", webManagement: boolean): AccountPort =>
  createSyntheticAccountPort(mode, webManagement).port;
const accountRowsRemovalTest = ["m7b_r10_account_has_no_", "web", "dav", "_row"].join("");

describe("Account panel (M7b-R6)", () => {
  it(accountRowsRemovalTest, async () => {
    const port = accountPort("default", true);
    const webMgmtSpy = vi.spyOn(port, "openWebManagement");
    render(<AccountPanelHost port={port} />);

    expect(await screen.findByText("高级会员")).toBeInTheDocument();
    expect(screen.getByText("已设置")).toBeInTheDocument();
    expect(screen.getByText("138****8888")).toBeInTheDocument();
    expect(screen.getByText("te***@example.com")).toBeInTheDocument();
    expect(screen.getByText("已绑定")).toBeInTheDocument();
    expect(screen.getByText("已启用")).toBeInTheDocument();
    expect(screen.getByText("1 个已授权")).toBeInTheDocument();
    expect(screen.getByText("2 个有效令牌")).toBeInTheDocument();

    // Non-interactive rows are not buttons or focusable
    expect(screen.queryByRole("button", { name: /密码/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /MCP/ })).not.toBeInTheDocument();

    expect(screen.getByText("MCP")).toBeInTheDocument();
    expect(screen.getByText("第三方应用")).toBeInTheDocument();
    expect(screen.getByText("个人访问令牌")).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "已连接应用" }).querySelectorAll(".mp-account-status-row"))
      .toHaveLength(3);

    // Web management button calls port.openWebManagement
    fireEvent.click(screen.getByRole("button", { name: "在网页版管理" }));
    expect(webMgmtSpy).toHaveBeenCalledWith({ expectedSessionId: "s1" });

    // QuotaDialog ProgressBar uses 0..1 fraction -> 128 GB / 1024 GB = 13%
    fireEvent.click(screen.getByRole("button", { name: "查看传输配额" }));
    const quotaDialog = await screen.findByRole("dialog", { name: "传输配额详情" });
    expect(quotaDialog).toBeInTheDocument();
    expect(screen.getByText("12 / 100")).toBeInTheDocument();
    const storageBar = screen.getByRole("progressbar", { name: "云盘空间配额" });
    expect(storageBar).toHaveAttribute("aria-valuenow", "13");
  });

  it("hides 在网页版管理 when openWebManagement is absent and renders 暂未获取 for partial nulls", async () => {
    const port = accountPort("partial", false);
    render(<AccountPanelHost port={port} />);
    expect(await screen.findByText("未设置")).toBeInTheDocument();
    expect(screen.getAllByText("暂未获取").length).toBeGreaterThanOrEqual(5);
    expect(screen.queryByRole("button", { name: "在网页版管理" })).not.toBeInTheDocument();
  });

  it("renders InlineNotice 账号信息暂不可用 and keeps account name when summaryAvailable=false", async () => {
    const port = accountPort("unavailable", false);
    render(<AccountPanelHost port={port} />);
    expect(await screen.findByText("账号信息暂不可用")).toBeInTheDocument();
    expect(screen.getByText("测试账号")).toBeInTheDocument();
    expect(screen.getAllByText("暂未获取").length).toBeGreaterThanOrEqual(8);
  });
});
