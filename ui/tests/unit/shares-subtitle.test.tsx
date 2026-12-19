import { render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import { record, sharePort } from "./share-fixture";

it("only renders the file-count subtitle when known", async () => {
  const list = vi.fn().mockResolvedValue({ items: [record, { ...record, id: "no-count", name: "无副标题", fileCount: null }], counts: null, nextCursor: null });
  render(<SharesPage sessionId="session" port={sharePort({ list })} contentRevision={0} onSessionChanged={vi.fn()} />);
  expect(await screen.findByText("1 个文件")).toBeInTheDocument();
  const nameCell = screen.getByRole("button", { name: /^测试文件/ }).closest("td")!;
  expect(nameCell).not.toHaveTextContent(/浏览|保存|关注/);
  expect(screen.getByRole("button", { name: "无副标题" })).toBeInTheDocument();
  expect(screen.queryByText("0 个文件")).toBeNull();
});
