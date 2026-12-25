import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createElement } from "react";
import { expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MenuItem } from "../../src/components/MenuItem";
import { TransfersPage } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

const uiRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const sourceRoot = path.join(uiRoot, "src");

function filesUnder(directory: string, extension: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const target = path.join(directory, entry.name);
    return entry.isDirectory() ? filesUnder(target, extension) : target.endsWith(extension) ? [target] : [];
  });
}

it("ru_02_dialogs_single_close_button", () => {
  const migratedDialogs = [
    "features/account/AccountDialog.tsx",
    "features/account/dialogs/QuotaDialog.tsx",
    "features/archive/dialogs/ArchivePasswordDialog.tsx",
    "features/cloud-downloads/dialogs/CloudCreateDialog.tsx",
    "features/settings/SettingsModal.tsx",
    "features/uploads/dialogs/UploadConfirmDialog.tsx",
  ];
  for (const relativePath of migratedDialogs) {
    const source = readFileSync(path.join(sourceRoot, relativePath), "utf8");
    expect(source, relativePath).not.toContain("mp-detail-close");
    expect(source, relativePath).toContain("<Dialog");
    expect(source, relativePath).toContain("title=");
  }
  const detailsSource = readFileSync(path.join(sourceRoot, "features/files/DriveDetails.tsx"), "utf8");
  expect(detailsSource).not.toContain("mp-detail-close");
  expect(detailsSource).toContain("<Dialog");
  expect(detailsSource).toContain('"data-dialog": "file-detail"');
  expect(detailsSource).toContain('labelledBy="drive-detail-title"');
  expect(detailsSource).toContain('id="drive-detail-title"');
  const dialogSource = readFileSync(path.join(sourceRoot, "components/Dialog.tsx"), "utf8");
  expect(dialogSource.match(/className="mp-detail-close"/g)).toHaveLength(1);
  expect(dialogSource).toContain("aria-label={closeLabel}");
  expect(dialogSource).toContain('event.key === "Escape"');
  expect(dialogSource).toContain("restoreTarget.focus");
});

it("ux_06_no_always_visible_destructive_row_actions", async () => {
  const transferCss = ["components/styles/components/task-row.css", "features/transfers/transfers.css"]
    .map((file) => readFileSync(path.join(sourceRoot, file), "utf8")).join("\n");
  const shareCss = readFileSync(path.join(sourceRoot, "features/shares/shares.css"), "utf8");
  const transfers = readFileSync(path.join(sourceRoot, "features/transfers/TransfersPage.tsx"), "utf8");
  const trash = readFileSync(path.join(sourceRoot, "features/trash/TrashPage.tsx"), "utf8");
  const cloud = readFileSync(path.join(sourceRoot, "features/cloud-downloads/CloudTasksPage.tsx"), "utf8");
  expect(transferCss).toContain(".mp-task-icon-action { opacity: 0; }");
  expect(transferCss).not.toMatch(/\.mp-task-icon-action\s*\{[^}]*\b(?:visibility\s*:\s*hidden|display\s*:\s*none|pointer-events\s*:\s*none)/);
  expect(transferCss).toContain('.mp-task-row[aria-selected="true"] .mp-task-icon-action { opacity: 1; }');
  expect(shareCss).toContain(".mp-share-row-action { opacity: 0; }");
  expect(shareCss).not.toMatch(/\.mp-share-row-action\s*\{[^}]*\b(?:visibility\s*:\s*hidden|display\s*:\s*none|pointer-events\s*:\s*none)/);
  expect(shareCss).toContain('.mp-share-table tbody tr[data-selected="true"] .mp-share-row-action { opacity: 1; }');
  // B4: the row menu of 传输 is built once for the … button and the right click; its entries are MenuItems.
  expect(transfers).toContain('<SelectionActionMenuItems ');
  expect(readFileSync(path.join(sourceRoot, "components/SelectionActionBar.tsx"), "utf8")).toContain('<MenuItem ');
  expect(trash).toContain('<MenuItem ');
  expect(cloud).toContain('<MenuItem ');
  const menu = render(createElement(MenuItem, null, "action"));
  expect(menu.getByRole("menuitem", { name: "action" })).toBeEnabled();
  menu.unmount();
  expect(transfers).not.toContain("mp-task-btn--danger");
  expect(shareCss).not.toContain("mp-share-destructive");

  const transferPort = port();
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0, task("completed")) });
    return vi.fn();
  });
  const user = userEvent.setup();
  render(createElement(TransfersPage, { sessionId: "session-1", transferPort,
    onBackToFiles: vi.fn(), onSessionChanged: vi.fn() }));
  await user.click(await screen.findByRole("button", { name: "已完成" }));
  const row = (await screen.findByRole("option")) as HTMLElement;
  row.focus();
  await user.tab();
  await user.tab();
  const more = screen.getByRole("button", { name: "更多操作 fixture.bin" });
  expect(more).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(await screen.findByRole("menu", { name: "传输操作" })).toBeVisible();
  cleanup();
});

it("ux_13_transfer_error_under_name", () => {
  const taskRow = readFileSync(path.join(sourceRoot, "components/TaskRow.tsx"), "utf8");
  const transferCss = ["components/styles/components/task-row.css", "features/transfers/transfers.css"]
    .map((file) => readFileSync(path.join(sourceRoot, file), "utf8")).join("\n");
  expect(taskRow).toMatch(/mp-task-info[\s\S]*mp-task-name[\s\S]*mp-task-failure[\s\S]*mp-task-meta/);
  // UIF Phase 3: truncation comes from the shared utility class and full text lives in title.
  expect(taskRow).toMatch(/className="mp-task-failure mp-text-truncate"[^>]*title=/);
  expect(transferCss).toMatch(/\.mp-task-failure\s*\{[^}]*color:\s*var\(--color-danger-text\)/s);
});

it("ux_19_logout_not_destructive_style", () => {
  const account = readFileSync(path.join(sourceRoot, "features/account/AccountDialog.tsx"), "utf8");
  const accountCss = readFileSync(path.join(sourceRoot, "features/account/account.css"), "utf8");
  expect(account).toMatch(/<Button variant="secondary" disabled=\{logoutPending\}/);
  expect(account).not.toContain("mp-account-logout-btn");
  expect(accountCss).not.toContain("mp-account-logout-btn");
});

it("ux_20_native_transfer_dialogs", () => {
  const download = readFileSync(path.join(sourceRoot, "features/transfers/dialogs/DownloadConfirmDialog.tsx"), "utf8");
  const removal = readFileSync(path.join(sourceRoot, "features/transfers/dialogs/TransferDeleteDialog.tsx"), "utf8");
  const transferCss = readFileSync(path.join(sourceRoot, "features/transfers/transfers.css"), "utf8");
  // UIF-06: both transfer dialogs render through the shared shell — the destination
  // picker on Dialog with a titled header (single shared close), removal on the
  // destructive ConfirmDialog (no header close button).
  expect(download).not.toContain("<dialog");
  expect(download).toContain("<Dialog");
  expect(download).toContain('className="mp-download-dialog"');
  expect(download).toContain('title={<h2 id="download-confirm-title">');
  expect(removal).not.toContain("<dialog");
  expect(removal).toContain("<ConfirmDialog");
  expect(removal).toContain('tier="destructive"');
  expect(removal).toContain('className="mp-delete-dialog"');
  expect(removal).not.toContain("mp-detail-close");
  // CHK-1 / TRF-D04: upload-only (and pure cancel) still render no delete-files option.
  expect(removal).toContain("if (uploadOnly || mode === \"cancel\") {");
  expect(transferCss).toContain("width: min(520px, calc(100vw - 32px))");
  expect(transferCss).toContain("width: min(620px, calc(100vw - 32px))");
});

it("mo_01_css_uses_motion_tokens", () => {
  const declarations = filesUnder(sourceRoot, ".css")
    .filter((file) => path.basename(file) !== "tokens.css")
    .flatMap((file) => readFileSync(file, "utf8").split(/\r?\n/).map((line, index) => ({ file, line, index })))
    .filter(({ line }) => /\b(?:transition|animation)(?:-duration)?\s*:/.test(line));
  for (const { file, line, index } of declarations) {
    const context = `${path.relative(sourceRoot, file)}:${index + 1}: ${line}`;
    const isInfiniteLoader = /\banimation\s*:/.test(line) && /\binfinite\b/.test(line) && /\blinear\b/.test(line);
    const durations = line.match(/(?<![\w-])(?:\d+(?:\.\d+)?|\.\d+)(?:ms|s)\b/g) ?? [];
    for (const duration of durations) {
      expect(duration === "0ms" || isInfiniteLoader, context).toBe(true);
    }
    if (file !== path.join(sourceRoot, "components/styles/tokens.css")) {
      expect(line, context).not.toMatch(/(?<![\w-])ease(?:-in|-out|-in-out)?(?![\w-])/);
    }
  }
  const viewerCss = readFileSync(path.join(sourceRoot, "features/viewer/viewer.css"), "utf8");
  expect(viewerCss).toMatch(/\/\* VWR-B04 requires an exact 120 ms cross-fade and image entrance\. \*\/\r?\n  transition: opacity var\(--motion-duration-fade-in\) var\(--motion-ease-standard\);/);
  expect(viewerCss).toContain("animation: mp-viewer-image-fade-in var(--motion-duration-fade-in) var(--motion-ease-standard) both;");
});

it("ru_03_features_reuse_shared_form_controls", () => {
  // Shrink-only legacy allowlist: never add new feature files here.
  // All new/updated feature views must reuse shared Select / Checkbox / Radio / SegmentedControl.
  const legacyAllowlist = new Set([
    "features/collections/components/CollectionMoveDialog.tsx",
    "features/collections/components/CollectionPageHeader.tsx",
    "features/collections/components/CollectionPickerDialog.tsx",
    "features/settings/sections/ProxySection.tsx",
  ]);
  const rawControlPattern = /<select\b|type\s*=\s*["'](?:checkbox|radio)["']/;
  const featureFiles = filesUnder(path.join(sourceRoot, "features"), ".tsx");
  const violations: string[] = [];
  for (const file of featureFiles) {
    const relativeFile = path.relative(sourceRoot, file).replaceAll("\\", "/");
    if (legacyAllowlist.has(relativeFile)) continue;
    const source = readFileSync(file, "utf8");
    if (rawControlPattern.test(source)) {
      violations.push(relativeFile);
    }
  }
  expect(violations, "Feature views must reuse shared Select/Checkbox/Radio/SegmentedControl instead of raw form controls").toEqual([]);
});

it("ui_r67_audited_feature_css_uses_theme_tokens", () => {
  // UI-R67: audited feature stylesheets must use --surface-* / --color-* / --glass-* tokens,
  // never hardcoded #hex / rgb() / rgba() colors.
  const auditedCssFiles = [
    "features/duplicates/duplicates.css",
    "features/batch-rename/batch-rename.css",
  ];
  const rawColorPattern = /#[0-9a-fA-F]{3,8}\b|\brgba?\s*\(/;
  const violations: string[] = [];
  for (const relativeFile of auditedCssFiles) {
    const lines = readFileSync(path.join(sourceRoot, relativeFile), "utf8").split(/\r?\n/);
    lines.forEach((line, index) => {
      if (rawColorPattern.test(line)) {
        violations.push(`${relativeFile}:${index + 1}: ${line.trim()}`);
      }
    });
  }
  expect(violations, "Audited feature CSS must use design tokens instead of hardcoded colors (UI-R67)").toEqual([]);
});
