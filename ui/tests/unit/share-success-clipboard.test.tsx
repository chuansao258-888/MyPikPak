import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ShareCreateDialog } from "../../src/features/shares";
import { detail, file, sharePort } from "./share-fixture";

for (const clipboardCopied of [true, false]) {
  it(`preserves the share when clipboardCopied is ${clipboardCopied}`, async () => {
    const create = vi.fn().mockResolvedValue({ ...detail, clipboardCopied });
    const copyLink = vi.fn().mockResolvedValue({ copied: true });
    render(<ShareCreateDialog entries={[file]} sessionId="session" port={sharePort({ create, copyLink })}
      onClose={vi.fn()} onChanged={vi.fn()} onSessionChanged={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "创建分享" }));
    expect(await screen.findByRole("heading", { name: "分享链接创建成功" })).toBeVisible();
    expect(screen.queryByLabelText("分享密码")).not.toBeInTheDocument();
    if (!clipboardCopied) {
      expect(screen.getByText("未能写入剪贴板，请点击“复制链接”重试")).toBeVisible();
      fireEvent.click(screen.getAllByRole("button", { name: "复制链接" }).at(-1)!);
      expect(await screen.findByText("分享链接已复制到剪贴板")).toBeVisible();
    }
    expect(create).toHaveBeenCalledTimes(1);
    expect(copyLink).toHaveBeenCalledTimes(clipboardCopied ? 0 : 1);
  });
}
