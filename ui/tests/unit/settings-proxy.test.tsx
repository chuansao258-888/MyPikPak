import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SettingsModal, useSettings, type SettingsPort } from "../../src/features/settings";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({ port }: { port: SettingsPort }) {
  const settings = useSettings({ port, sessionId: "s1", open: true });
  return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
}

describe("Settings proxy section", () => {
  it("px_09_socks_note_visible", async () => {
    render(<Harness port={createSyntheticSettingsPort("default")} />);
    fireEvent.click(await screen.findByRole("button", { name: "代理" }));
    expect(screen.getByText(/视频播放仅支持 HTTP 代理；SOCKS5 与系统代理不作用于视频流/)).toBeInTheDocument();
    expect(screen.getByText(/不支持 PAC 自动配置脚本/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("radio", { name: /SOCKS5 代理/ }));
    expect(screen.getByText(/视频播放仅支持 HTTP 代理；SOCKS5 与系统代理不作用于视频流/)).toBeInTheDocument();
  });

  it("px_09_error_code_messages", async () => {
    const port = createSyntheticSettingsPort("default");
    port.testProxy = async () => ({ ok: false, activeConfigLabel: "系统代理", code: "proxy_unreachable" });
    const { rerender } = render(<Harness port={port} />);
    fireEvent.click(await screen.findByRole("button", { name: "代理" }));
    fireEvent.click(screen.getByRole("radio", { name: /HTTP 代理/ }));
    fireEvent.change(screen.getByLabelText("服务器地址"), { target: { value: "127.0.0.1" } });
    fireEvent.change(screen.getByLabelText("端口"), { target: { value: "8080" } });
    fireEvent.click(await screen.findByRole("button", { name: "测试并保存" }));
    expect(await screen.findByText(/无法连接代理服务器。已保留当前生效配置/)).toBeInTheDocument();

    const saveFailure = createSyntheticSettingsPort("default");
    saveFailure.testProxy = async () => ({ ok: true, label: "http://127.0.0.1:8080" });
    saveFailure.update = async () => ({ status: "proxy_test_failed", activeLabel: "系统代理", code: "proxy_auth_failed" });
    // Flush the new port's settings and the form reset before selecting HTTP.
    await act(async () => { rerender(<Harness port={saveFailure} />); });
    fireEvent.click(await screen.findByRole("button", { name: "代理" }));
    fireEvent.click(screen.getByRole("radio", { name: /HTTP 代理/ }));
    fireEvent.change(screen.getByLabelText("服务器地址"), { target: { value: "127.0.0.1" } });
    fireEvent.change(screen.getByLabelText("端口"), { target: { value: "8080" } });
    fireEvent.click(await screen.findByRole("button", { name: "测试并保存" }));
    expect(await screen.findByText(/代理认证失败。已保留当前生效配置/)).toBeInTheDocument();
  });

  it("tests and saves proxy, clears password from DOM, and keeps active config on test failure", async () => {
    const okPort = createSyntheticSettingsPort("default");
    const updateSpy = vi.spyOn(okPort, "update");
    const { rerender } = render(<Harness port={okPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "代理" }));

    fireEvent.click(await screen.findByRole("radio", { name: /HTTP 代理/ }));
    fireEvent.change(screen.getByLabelText("服务器地址"), { target: { value: "127.0.0.1" } });
    fireEvent.change(screen.getByLabelText("端口"), { target: { value: "7890" } });
    fireEvent.change(screen.getByLabelText("用户名（可选）"), { target: { value: "proxy-user" } });
    expect(screen.getByText("登录与验证窗口不使用带认证的代理。")).toBeInTheDocument();
    const passInput = screen.getByLabelText("密码（可选）") as HTMLInputElement;
    fireEvent.change(passInput, { target: { value: "s3cr3t" } });
    fireEvent.click(screen.getByRole("button", { name: "测试并保存" }));

    await waitFor(() => expect(updateSpy).toHaveBeenCalled());
    expect(screen.queryByText("已保存")).toBeNull();
    // PX-UX-01: modes that skip the network test say "保存", custom modes "测试并保存".
    fireEvent.click(screen.getByRole("radio", { name: /跟随系统代理/ }));
    expect(await screen.findByRole("button", { name: "保存" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "测试并保存" })).toBeNull();
    expect(screen.getByText("登录与验证窗口将在重启后使用新代理。")).toBeInTheDocument();
    expect(passInput.value).toBe("");
    expect(document.body.innerHTML).not.toContain("s3cr3t");
    expect(updateSpy).toHaveBeenCalled();

    const failPort = createSyntheticSettingsPort("proxy-fail");
    const failUpdateSpy = vi.spyOn(failPort, "update");
    await act(async () => { rerender(<Harness port={failPort} />); });
    fireEvent.click(await screen.findByRole("button", { name: "代理" }));
    fireEvent.click(screen.getByRole("radio", { name: /HTTP 代理/ }));
    fireEvent.change(screen.getByLabelText("服务器地址"), { target: { value: "127.0.0.1" } });
    fireEvent.change(screen.getByLabelText("端口"), { target: { value: "8080" } });
    fireEvent.click(await screen.findByRole("button", { name: "测试并保存" }));
    await waitFor(() => expect(screen.getByText(/无法连接代理服务器。已保留当前生效配置/)).toBeInTheDocument());
    expect(failUpdateSpy).not.toHaveBeenCalled();
  });
});
