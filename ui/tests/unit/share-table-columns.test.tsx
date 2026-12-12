import { render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import { record, sharePort } from "./share-fixture";

it("uses each declared alignment on matching share headers and cells, with revoke only in active action cells", async () => {
  const list = vi.fn().mockResolvedValue({ items: [record, { ...record, id: "expired", status: "expired" as const }], counts: null, nextCursor: null });
  render(<SharesPage sessionId="session" port={sharePort({ list, issueConfirmation: vi.fn(), revoke: vi.fn() })} contentRevision={0} onSessionChanged={vi.fn()} />);
  const headers = await screen.findAllByRole("columnheader");
  const rows = await screen.findAllByRole("row");
  const activeCells = within(rows[1]!).getAllByRole("cell");
  for (let index = 0; index < headers.length; index += 1) {
    expect(headers[index]!.className).toContain(activeCells[index]!.className.match(/mp-share-table-align--\w+/)![0]);
  }
  expect(within(activeCells[5]!).queryByRole("button")).toBeNull();
  // CONS-R8 (SEL-A06): the row action uses the one verb 取消分享.
  expect(within(activeCells[7]!).getByRole("button", { name: /取消分享/ })).toBeInTheDocument();
  expect(within(rows[2]!).queryByRole("button", { name: /取消分享/ })).toBeNull();
});
