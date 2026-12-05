import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";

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
  const nativeDetails = readFileSync(path.join(sourceRoot, "features/files/DriveDetails.tsx"), "utf8");
  expect(nativeDetails).toContain('<dialog');
  expect(nativeDetails).toContain('data-dialog="file-detail"');
  expect(nativeDetails).toContain('aria-label="关闭"');
  const dialogSource = readFileSync(path.join(sourceRoot, "components/Dialog.tsx"), "utf8");
  expect(dialogSource.match(/className="mp-detail-close"/g)).toHaveLength(1);
  expect(dialogSource).toContain('aria-label="关闭"');
  expect(dialogSource).toContain('event.key === "Escape"');
  expect(dialogSource).toContain("restoreTarget.focus");
});

it("ux_06_no_always_visible_destructive_row_actions", () => {
  const transferCss = readFileSync(path.join(sourceRoot, "components/styles/features/transfers.css"), "utf8");
  const shareCss = readFileSync(path.join(sourceRoot, "features/shares/shares.css"), "utf8");
  const transfers = readFileSync(path.join(sourceRoot, "features/transfers/TransfersPage.tsx"), "utf8");
  const trash = readFileSync(path.join(sourceRoot, "features/trash/TrashPage.tsx"), "utf8");
  const cloud = readFileSync(path.join(sourceRoot, "features/cloud-downloads/CloudTasksPage.tsx"), "utf8");
  expect(transferCss).toContain(".mp-task-icon-action { opacity: 0; pointer-events: none; }");
  expect(shareCss).toContain(".mp-share-row-action { opacity: 0; pointer-events: none; }");
  expect(transfers).toContain('role="menuitem"');
  expect(trash).toContain('role="menuitem"');
  expect(cloud).toContain('role="menuitem"');
  expect(transfers).not.toContain("mp-task-btn--danger");
  expect(shareCss).not.toContain("mp-share-destructive");
});

it("ux_13_transfer_error_under_name", () => {
  const taskRow = readFileSync(path.join(sourceRoot, "components/TaskRow.tsx"), "utf8");
  const transferCss = readFileSync(path.join(sourceRoot, "components/styles/features/transfers.css"), "utf8");
  expect(taskRow).toMatch(/mp-task-info[\s\S]*mp-task-name[\s\S]*mp-task-failure[\s\S]*mp-task-meta/);
  expect(transferCss).toMatch(/\.mp-task-failure\s*\{[^}]*color:\s*var\(--color-danger-text\)[^}]*text-overflow:\s*ellipsis[^}]*white-space:\s*nowrap/s);
});

it("ux_19_logout_not_destructive_style", () => {
  const account = readFileSync(path.join(sourceRoot, "features/account/AccountDialog.tsx"), "utf8");
  const accountCss = readFileSync(path.join(sourceRoot, "components/styles/features/account.css"), "utf8");
  expect(account).toMatch(/<Button variant="secondary" disabled=\{logoutPending\}/);
  expect(account).not.toContain("mp-account-logout-btn");
  expect(accountCss).not.toContain("mp-account-logout-btn");
});

it("ux_20_native_transfer_dialogs", () => {
  const download = readFileSync(path.join(sourceRoot, "features/transfers/dialogs/DownloadConfirmDialog.tsx"), "utf8");
  const removal = readFileSync(path.join(sourceRoot, "features/transfers/dialogs/TransferDeleteDialog.tsx"), "utf8");
  const transferCss = readFileSync(path.join(sourceRoot, "components/styles/features/transfers.css"), "utf8");
  expect(download).toContain('<dialog ref={dialog} className="mp-dialog mp-glass mp-download-dialog"');
  expect(download).toContain('aria-label="关闭"');
  expect(removal).toContain('<dialog ref={dialog} className="mp-dialog mp-glass mp-delete-dialog"');
  expect(removal).toContain('aria-label="关闭"');
  expect(removal).toContain("if (uploadOnly) {");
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
    const relativeFile = path.relative(sourceRoot, file).replaceAll("\\", "/");
    const isVwrB04CrossFade = relativeFile === "components/styles/features/viewer.css" &&
      (line.trim() === "transition: opacity 120ms var(--motion-ease-standard);" ||
        line.trim() === "animation: mp-viewer-image-fade-in 120ms var(--motion-ease-standard) both;");
    const durations = line.match(/(?<![\w-])(?:\d+(?:\.\d+)?|\.\d+)(?:ms|s)\b/g) ?? [];
    for (const duration of durations) {
      expect(duration === "0ms" || isInfiniteLoader || (duration === "120ms" && isVwrB04CrossFade), context).toBe(true);
    }
    if (file !== path.join(sourceRoot, "components/styles/tokens.css")) {
      expect(line, context).not.toMatch(/(?<![\w-])ease(?:-in|-out|-in-out)?(?![\w-])/);
    }
  }
  const viewerCss = readFileSync(path.join(sourceRoot, "components/styles/features/viewer.css"), "utf8");
  expect(viewerCss).toMatch(/\/\* VWR-B04 requires an exact 120 ms cross-fade and image entrance\. \*\/\r?\n  transition: opacity 120ms var\(--motion-ease-standard\);/);
  expect(viewerCss).toContain("animation: mp-viewer-image-fade-in 120ms var(--motion-ease-standard) both;");
});
