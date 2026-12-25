import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ContentErrorBoundary } from "../../src/app/WorkspacePages/ContentErrorBoundary";
import { PageShell } from "../../src/app/WorkspacePages/pageShells";

// RCM-1 (live-check round 015): loading and error states are page area too. That includes the two
// stand-ins of a page: the shell while its chunk loads and the notice when it failed to render.
beforeEach(() => { vi.spyOn(console, "error").mockImplementation(() => undefined); });
afterEach(() => vi.restoreAllMocks());

const pageMenu = () => screen.getByRole("menu", { name: "页面空白处操作" });

it("RCM-1 the shell of a loading page opens the page menu, 刷新 cannot run yet", () => {
  render(<div className="mp-main-col"><PageShell title="影库" /></div>);
  expect(fireEvent.contextMenu(screen.getByRole("heading", { name: "影库" }))).toBe(false);
  expect(within(pageMenu()).getByRole("menuitem", { name: "刷新" })).toBeDisabled();
});

it("RCM-1 a page that failed to render opens the page menu, 刷新 does what 重试 does", () => {
  let broken = true;
  const Page = () => { if (broken) throw new Error("boom"); return <p>页面内容</p>; };
  render(<div className="mp-main-col"><ContentErrorBoundary><Page /></ContentErrorBoundary></div>);
  fireEvent.contextMenu(screen.getByRole("button", { name: "重试" }));
  broken = false;
  fireEvent.click(within(pageMenu()).getByRole("menuitem", { name: "刷新" }));
  expect(screen.getByText("页面内容")).toBeVisible();
});
