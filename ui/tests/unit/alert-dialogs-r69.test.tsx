import fs from "node:fs";
import path from "node:path";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { CleanupDialog } from "../../src/features/duplicates/components/CleanupDialog";
import { TrashConfirmDialog } from "../../src/features/trash/dialogs/TrashConfirmDialog";
import { HistoryClearDialog } from "../../src/features/history/dialogs/HistoryClearDialog";
import { NotificationsSection } from "../../src/features/settings/sections/NotificationsSection";
import type { ConfirmState } from "../../src/features/trash/state/types";
import type { ClearConfirmState } from "../../src/features/history/hooks/useHistory";
import type { SettingsValues } from "../../src/features/settings/state/types";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");

function readSrc(relativePath: string): string {
  return fs.readFileSync(path.join(UI_ROOT, relativePath), "utf8");
}

function alertDialog(): HTMLElement {
  const dialog = screen.getByRole("dialog");
  expect(dialog.className).toContain("mp-dialog-panel--alert");
  // UIA-R4: Cancel and Escape are the only exits (stage-i §2.5); no redundant ✕.
  expect(dialog.querySelector(".mp-detail-close")).toBeNull();
  return dialog;
}

function bodyParagraphs(dialog: HTMLElement): HTMLElement[] {
  const body = dialog.querySelector(".mp-dialog-body");
  expect(body).not.toBeNull();
  return Array.from((body as HTMLElement).querySelectorAll("p"));
}

function footerButtons(dialog: HTMLElement): HTMLElement[] {
  const footer = dialog.querySelector(".mp-dialog-footer");
  expect(footer).not.toBeNull();
  return within(footer as HTMLElement).getAllByRole("button");
}

it("ui_r69_cleanup_dialog_uses_alert_layout_and_desc", () => {
  const onCancel = vi.fn();
  const onConfirm = vi.fn();
  render(
    <CleanupDialog
      open
      count={2}
      bytes={2_000_000}
      membershipCount={1}
      pending={false}
      onCancel={onCancel}
      onConfirm={onConfirm}
    />,
  );

  const dialog = alertDialog();
  expect(dialog.className).toContain("mp-dialog-panel");

  const paragraphs = bodyParagraphs(dialog);
  expect(paragraphs.length).toBe(3);
  for (const paragraph of paragraphs) {
    expect(paragraph.className).toContain("mp-dialog-desc");
  }

  const buttons = footerButtons(dialog);
  expect(buttons).toHaveLength(2);
  expect(buttons[0]).toHaveTextContent("取消");
  expect(buttons[0]!.className).not.toContain("mp-btn--danger-tint");
  expect(buttons[1]).toHaveTextContent("移入回收站");
  expect(buttons[1]!.className).toContain("mp-btn--danger-tint");

  fireEvent.click(buttons[0]!);
  expect(onCancel).toHaveBeenCalledTimes(1);
  fireEvent.click(buttons[1]!);
  expect(onConfirm).toHaveBeenCalledTimes(1);
});

it("ui_r69_trash_confirm_dialog_keeps_mode_class_and_uses_alert_layout", () => {
  const onSubmit = vi.fn();
  const onClose = vi.fn();
  const confirm: ConfirmState = {
    mode: "empty_all",
    count: 7,
    confirmationToken: "token",
    selection: "empty_all",
    origin: null,
  };
  render(<TrashConfirmDialog confirm={confirm} onSubmit={onSubmit} onClose={onClose} />);

  const dialog = alertDialog();
  expect(dialog.className).toContain("mp-confirm-dialog");
  expect(dialog.className).toContain("mp-confirm-dialog--empty_all");

  const paragraphs = bodyParagraphs(dialog);
  expect(paragraphs).toHaveLength(1);
  expect(paragraphs[0]!.className).toContain("mp-dialog-desc");

  const buttons = footerButtons(dialog);
  expect(buttons).toHaveLength(2);
  expect(buttons[0]).toHaveTextContent("取消");
  expect(buttons[0]!.className).not.toContain("mp-btn--danger-tint");
  expect(buttons[1]).toHaveTextContent("清空回收站");
  // UIA-R3: destructive confirm carries the danger tint, distinct from Cancel (UI-R69).
  expect(buttons[1]!.className).toContain("mp-btn--danger-tint");
  expect(buttons[1]!.className).toContain("mp-btn--secondary");

  fireEvent.click(buttons[0]!);
  expect(onClose).toHaveBeenCalledTimes(1);
  fireEvent.click(buttons[1]!);
  expect(onSubmit).toHaveBeenCalledTimes(1);
});

it("ui_r69_history_clear_dialog_uses_alert_layout_and_desc", () => {
  const onCancel = vi.fn();
  const onConfirm = vi.fn();
  const confirm: ClearConfirmState = {
    scope: { kind: "all" },
    token: "token",
    affectedCount: 3,
    loadingToken: false,
    submitting: false,
    notice: null,
    origin: null,
  };
  render(<HistoryClearDialog confirm={confirm} onCancel={onCancel} onConfirm={onConfirm} />);

  const dialog = alertDialog();
  expect(dialog.className).toContain("mp-history-clear-dialog");

  const paragraphs = bodyParagraphs(dialog);
  expect(paragraphs.length).toBeGreaterThan(0);
  expect(paragraphs[0]!.className).toContain("mp-dialog-desc");

  const buttons = footerButtons(dialog);
  expect(buttons).toHaveLength(2);
  expect(buttons[0]).toHaveTextContent("取消");
  expect(buttons[1]).toHaveTextContent("确认清除");

  fireEvent.click(buttons[0]!);
  expect(onCancel).toHaveBeenCalledTimes(1);
  fireEvent.click(buttons[1]!);
  expect(onConfirm).toHaveBeenCalledTimes(1);
});

it("ui_r69_notifications_clear_cache_dialog_uses_alert_layout_and_desc", async () => {
  const values: SettingsValues = {
    "desktop.launch_at_login": false,
    "general.prevent_sleep": false,
    "general.clipboard_magnet": true,
    "desktop.magnet_protocol": false,
    "general.clipboard_share": true,
    "desktop.gpu_acceleration": true,
    "desktop.compat_rendering": false,
    "appearance.wallpaper": { kind: "default" },
    "appearance.blur": 0.5,
    "appearance.brightness": 1,
    "appearance.transparency": 0.5,
    "appearance.sidebar_blur": 0.5,
    "transfer.max_concurrent": 3,
    "transfer.global_rate_limit_kib": 0,
    "download.default_directory": { grant: "grant", label: "Downloads" },
    "transfer.ask_before_download": false,
    "notifications.task_completed": true,
    "notifications.task_failed": true,
    "network.proxy": { mode: "system" },
  };
  const onClearCache = vi.fn(async () => undefined);
  render(
    <NotificationsSection
      values={values}
      notificationPermission="granted"
      cacheBytes={1024 * 1024}
      canClearCache
      cacheClearing={false}
      cacheClearedMsg={null}
      savingKeys={{}}
      feedback={{}}
      onUpdate={vi.fn()}
      onClearCache={onClearCache}
    />,
  );

  fireEvent.click(screen.getByRole("button", { name: "清理缓存" }));

  const dialog = alertDialog();
  expect(dialog.className).toContain("mp-confirm-dialog");

  const paragraphs = bodyParagraphs(dialog);
  expect(paragraphs).toHaveLength(1);
  expect(paragraphs[0]!.className).toContain("mp-dialog-desc");

  const buttons = footerButtons(dialog);
  expect(buttons).toHaveLength(2);
  expect(buttons[0]).toHaveTextContent("取消");
  expect(buttons[1]).toHaveTextContent("确认清理");

  fireEvent.click(buttons[0]!);
  expect(screen.queryByRole("dialog")).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "清理缓存" }));
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "确认清理" }));
  expect(onClearCache).toHaveBeenCalledTimes(1);
  await screen.findByRole("button", { name: "清理缓存" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

describe("ui_r69 page-level alerts keep business classes", () => {
  it("ui_r69_cloud_tasks_remove_dialog_uses_alert_layout_and_desc", () => {
    const source = readSrc("src/features/cloud-downloads/CloudTasksPage.tsx");
    expect(source).toContain('className="mp-cloud-confirm mp-dialog-panel--alert"');
    expect(source).toContain('<p className="mp-dialog-desc">{labels.removeBody}</p>');
  });

  it("ui_r69_shares_revoke_dialog_uses_alert_layout", () => {
    const source = readSrc("src/features/shares/SharesPage.tsx");
    expect(source).toContain('className="mp-share-dialog mp-share-revoke mp-dialog-panel--alert"');
    expect(source).toContain('<p className="mp-dialog-desc">撤销后原链接失效；源文件不受影响。</p>');
  });

  it("ui_r69_workspace_logout_and_window_close_dialogs_use_alert_layout", () => {
    const source = readSrc("src/app/WorkspaceDialogs.tsx");
    const alertMatches = source.match(/className="mp-logout-confirm mp-dialog-panel--alert"/g) ?? [];
    expect(alertMatches).toHaveLength(2);
    expect(source.match(/className="mp-dialog-desc"/g)?.length ?? 0).toBeGreaterThanOrEqual(2);
  });
});

describe("ui_r69 alert CSS overrides page-level sizing", () => {
  const css = () => readSrc("src/components/styles/components/dialog.css");

  it("ui_r69_alert_panel_sets_compact_geometry_with_higher_specificity", () => {
    expect(css()).toMatch(
      /\.mp-dialog-mask \.mp-dialog-panel\.mp-dialog-panel--alert\s*\{[^}]*width:\s*min\(380px, calc\(100vw - 32px\)\);[^}]*min-height:\s*0;[^}]*height:\s*auto;/,
    );
  });

  it("ui_r69_alert_body_does_not_stretch_and_multi_paragraphs_get_spacing", () => {
    expect(css()).toMatch(/\.mp-dialog-panel--alert \.mp-dialog-body\s*\{[^}]*flex:\s*0 1 auto;/);
    expect(css()).toMatch(/\.mp-dialog-panel--alert \.mp-dialog-desc \+ \.mp-dialog-desc\s*\{[^}]*margin-top:\s*6px;/);
  });

  it("ui_r69_alert_footer_is_equal_width_grid", () => {
    expect(css()).toMatch(
      /\.mp-dialog-panel\.mp-dialog-panel--alert \.mp-dialog-footer\s*\{[^}]*grid-template-columns:\s*1fr 1fr;[^}]*min-height:\s*0;/,
    );
  });
});