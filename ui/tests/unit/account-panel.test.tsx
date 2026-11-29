import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AccountDialog } from "../../src/features/account";
import { createSyntheticAccountPort } from "../../preview/scenarios/account";

describe("Account panel (M7b-R6)", () => {
  it("renders read-only login & integration rows, opens WebDAV/Quota dialogs, and checks ProgressBar 0..1 fraction (M7B-U-02)", async () => {
    const port = createSyntheticAccountPort("default", true).port;
    const webMgmtSpy = vi.spyOn(port, "openWebManagement");
    render(
      <AccountDialog
        open
        sessionId="s1"
        accountLabel="测试账号"
        port={port}
        onClose={() => {}}
        onRequestLogout={() => {}}
      />,
    );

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

    // WebDAV row is interactive and opens WebDavDialog
    fireEvent.click(screen.getByRole("button", { name: /WebDAV/ }));
    expect(await screen.findByRole("dialog", { name: "WebDAV 访问说明" })).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole("button", { name: "关闭" })[1]!);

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
    const port = createSyntheticAccountPort("partial", false).port;
    render(
      <AccountDialog
        open
        sessionId="s1"
        accountLabel="测试账号"
        port={port}
        onClose={() => {}}
        onRequestLogout={vi.fn()}
      />,
    );
    expect(await screen.findByText("未设置")).toBeInTheDocument();
    expect(screen.getAllByText("暂未获取").length).toBeGreaterThanOrEqual(5);
    expect(screen.queryByRole("button", { name: "在网页版管理" })).not.toBeInTheDocument();
  });

  it("renders InlineNotice 账号信息暂不可用 and keeps account name when summaryAvailable=false", async () => {
    const port = createSyntheticAccountPort("unavailable", false).port;
    render(
      <AccountDialog
        open
        sessionId="s1"
        accountLabel="测试账号"
        port={port}
        onClose={() => {}}
        onRequestLogout={vi.fn()}
      />,
    );
    expect(await screen.findByText("账号信息暂不可用")).toBeInTheDocument();
    expect(screen.getByText("测试账号")).toBeInTheDocument();
    expect(screen.getAllByText("暂未获取").length).toBeGreaterThanOrEqual(8);
  });
});
