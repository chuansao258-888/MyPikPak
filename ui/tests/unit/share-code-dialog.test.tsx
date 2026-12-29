import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ShareCodeDialog } from "../../src/features/search";

function dialog(resolve: (input: { shareCode: string; passcode?: string | null }) => Promise<unknown>) {
  const onValid = vi.fn();
  const onClose = vi.fn();
  render(
    <ShareCodeDialog open sessionId="s1" resolve={resolve as never} originElement={null}
      onClose={onClose} onValid={onValid} onSessionChanged={vi.fn()} />,
  );
  return { onValid, onClose };
}

async function typeCode(code: string) {
  const input = await screen.findByLabelText("分享链接或分享码");
  fireEvent.change(input, { target: { value: code } });
  return input;
}

describe("share code dialog (M7-D03, M7-AC-02, LC-115)", () => {
  it("lc115 the code dialog has both fields and reads a pasted text", async () => {
    const resolve = vi.fn(async () => ({ status: "ok", shareCode: "DEMO42" }));
    const { onValid } = dialog(resolve);
    expect(await screen.findByRole("dialog", { name: "打开分享" })).toBeInTheDocument();
    const codeInput = screen.getByLabelText("分享链接或分享码") as HTMLInputElement;
    const passcodeInput = screen.getByLabelText("提取码") as HTMLInputElement;
    expect(passcodeInput).toHaveAttribute("placeholder", "没有就留空");
    expect(screen.queryByText(/独立入口/)).not.toBeInTheDocument();

    fireEvent.paste(codeInput, {
      clipboardData: { getData: () => "看看这个分享 https://mypikpak.com/s/DEMO42 提取码: ab12" },
    });
    expect(codeInput.value).toBe("DEMO42");
    expect(passcodeInput.value).toBe("ab12");

    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    await waitFor(() => expect(resolve).toHaveBeenCalledWith({
      shareCode: "DEMO42", passcode: "ab12", expectedSessionId: "s1",
    }));
    await waitFor(() => expect(onValid).toHaveBeenCalledWith("DEMO42", "ab12"));
  });

  it("submits a valid code, closes and routes to the 155 preview", async () => {
    const resolve = vi.fn(async () => ({ status: "ok" }));
    const { onValid } = dialog(resolve);
    await typeCode("DEMO-42");
    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    await waitFor(() => expect(resolve).toHaveBeenCalledWith({
      shareCode: "DEMO-42", passcode: null, expectedSessionId: "s1",
    }));
    await waitFor(() => expect(onValid).toHaveBeenCalledWith("DEMO-42", null));
  });

  it("keeps the draft on an invalid code and never routes", async () => {
    const { onValid } = dialog(vi.fn(async () => ({ status: "unavailable", reason: "not_found" })));
    await typeCode("DEMO-BAD");
    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    await screen.findByText("分享码无效或已失效，请检查后重试。");
    expect(onValid).not.toHaveBeenCalled();
    expect((screen.getByLabelText("分享链接或分享码") as HTMLInputElement).value).toBe("DEMO-BAD");
  });

  it("marks and focuses the passcode field on passcode_required and retries", async () => {
    const resolve = vi.fn()
      .mockResolvedValueOnce({ status: "passcode_required" })
      .mockResolvedValueOnce({ status: "ok" });
    const { onValid } = dialog(resolve);
    await typeCode("DEMO-PASS");
    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    const passcode = await screen.findByLabelText("提取码");
    await waitFor(() => expect(passcode).toHaveFocus());
    expect(screen.getByText("该分享需要提取码")).toBeInTheDocument();
    fireEvent.change(passcode, { target: { value: "1234" } });
    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    await waitFor(() => expect(onValid).toHaveBeenCalledWith("DEMO-PASS", "1234"));
    expect(resolve.mock.calls[1]?.[0]).toEqual({
      shareCode: "DEMO-PASS", passcode: "1234", expectedSessionId: "s1",
    });
  });

  it("reports wrong passcodes on the field and keeps drafts for a corrected retry", async () => {
    const resolve = vi.fn()
      .mockResolvedValueOnce({ status: "passcode_required" })
      .mockRejectedValueOnce({ code: "passcode_invalid", messageKey: "share.passcode_invalid", retry: "manual" })
      .mockResolvedValueOnce({ status: "ok" });
    const { onValid } = dialog(resolve);
    await typeCode("DEMO-PASS");
    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    const passcode = await screen.findByLabelText("提取码");
    fireEvent.change(passcode, { target: { value: "1234" } });
    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    await screen.findByText("提取码不正确，请重新输入。");
    expect(onValid).not.toHaveBeenCalled();
    expect((screen.getByLabelText("分享链接或分享码") as HTMLInputElement).value).toBe("DEMO-PASS");
    fireEvent.change(screen.getByLabelText("提取码"), { target: { value: "2468" } });
    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    await waitFor(() => expect(onValid).toHaveBeenCalledWith("DEMO-PASS", "2468"));
  });

  it("requires a non-empty code and surfaces a field error only", async () => {
    const resolve = vi.fn();
    dialog(resolve);
    fireEvent.click(await screen.findByRole("button", { name: "查看分享" }));
    expect(await screen.findByText("请输入分享码。")).toBeInTheDocument();
    expect(resolve).not.toHaveBeenCalled();
  });

  it("LC-25 routes with the normalized shareCode returned by share_resolve", async () => {
    const resolve = vi.fn(async () => ({ status: "ok", shareCode: "NORM-42" }));
    const { onValid } = dialog(resolve);
    await typeCode("https://mypikpak.com/s/NORM-42?from=copy");
    fireEvent.click(screen.getByRole("button", { name: "查看分享" }));
    await waitFor(() => expect(onValid).toHaveBeenCalledExactlyOnceWith("NORM-42", null));
  });
});
