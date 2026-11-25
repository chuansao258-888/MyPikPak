import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SettingsModal, useSettings, type SettingsPort } from "../../src/features/settings";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({ port }: { port: SettingsPort }) {
  const settings = useSettings({ port, sessionId: "s1", open: true });
  return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
}

describe("Settings proxy section", () => {
  it("tests and saves proxy, clears password from DOM, and keeps active config on test failure", async () => {
    const okPort = createSyntheticSettingsPort("default");
    const updateSpy = vi.spyOn(okPort, "update");
    const { rerender } = render(<Harness port={okPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "代理" }));

    fireEvent.click(await screen.findByRole("radio", { name: /HTTP 代理/ }));
    fireEvent.change(screen.getByLabelText("服务器地址"), { target: { value: "127.0.0.1" } });
    fireEvent.change(screen.getByLabelText("端口"), { target: { value: "7890" } });
    const passInput = screen.getByLabelText("密码（可选）") as HTMLInputElement;
    fireEvent.change(passInput, { target: { value: "s3cr3t" } });
    fireEvent.click(screen.getByRole("button", { name: "测试并保存" }));

    await waitFor(() => expect(screen.getByText("已保存")).toBeInTheDocument());
    expect(passInput.value).toBe("");
    expect(document.body.innerHTML).not.toContain("s3cr3t");
    expect(updateSpy).toHaveBeenCalled();

    const failPort = createSyntheticSettingsPort("proxy-fail");
    const failUpdateSpy = vi.spyOn(failPort, "update");
    rerender(<Harness port={failPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "代理" }));
    fireEvent.click(await screen.findByRole("button", { name: "测试并保存" }));
    await waitFor(() => expect(screen.getByText(/代理连接测试失败，已保留当前生效配置/)).toBeInTheDocument());
    expect(failUpdateSpy).not.toHaveBeenCalled();
  });
});
