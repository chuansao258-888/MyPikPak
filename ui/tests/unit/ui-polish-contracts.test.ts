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
    "features/files/DriveDetails.tsx",
    "features/settings/SettingsModal.tsx",
    "features/transfers/dialogs/DownloadConfirmDialog.tsx",
    "features/transfers/dialogs/TransferDeleteDialog.tsx",
    "features/uploads/dialogs/UploadConfirmDialog.tsx",
  ];
  for (const relativePath of migratedDialogs) {
    const source = readFileSync(path.join(sourceRoot, relativePath), "utf8");
    expect(source, relativePath).not.toContain("mp-detail-close");
    expect(source, relativePath).toContain("<Dialog");
    expect(source, relativePath).toContain("title=");
  }
  const dialogSource = readFileSync(path.join(sourceRoot, "components/Dialog.tsx"), "utf8");
  expect(dialogSource.match(/className="mp-detail-close"/g)).toHaveLength(1);
  expect(dialogSource).toContain('aria-label="关闭"');
  expect(dialogSource).toContain('event.key === "Escape"');
  expect(dialogSource).toContain("restoreTarget.focus");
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
});
