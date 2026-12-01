import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { LoginPage } from "../../src/features/login";

describe("IDN-06 login card shows identity_unavailable message", () => {
  it("renders the distinct official-client guidance", async () => {
    render(<LoginPage sessionPort={{ startLogin: vi.fn().mockRejectedValue({ code: "identity_unavailable", messageKey: "ipc.identity_unavailable", retry: "none" }), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() }} onAuthenticated={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    expect(await screen.findByText("未找到官方 PikPak 客户端。请先安装官方客户端，然后重新打开 MyPikPak。")).toBeInTheDocument();
  });
});
