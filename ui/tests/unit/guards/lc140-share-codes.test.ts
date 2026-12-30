import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { clipboard } from "../../../src/locales/zh-CN/clipboard";
import { shareErrors } from "../../../src/locales/zh-CN/shares";

// LC-140: every IPC code beginning with `share_` in crates/desktop/src/ipc/error.rs
// has an entry in shareSaveFailureReasons, or stands here with the reason why a save cannot meet it.
const NOT_FROM_SHARE_SAVE: Readonly<Record<string, string>> = {};

describe("LC-140 share error words", () => {
  it("lc140_every_share_code_has_its_words", () => {
    const errorRsPath = path.resolve(import.meta.dirname, "../../../../crates/desktop/src/ipc/error.rs");
    const source = fs.readFileSync(errorRsPath, "utf8");
    const codes = new Set<string>();
    for (const match of source.matchAll(/=>\s*\("(share_[a-z0-9_]+)"/g)) {
      codes.add(match[1]!);
    }
    expect(codes.size).toBeGreaterThan(0);

    const missing = [...codes].filter(
      (code) => !(code in clipboard.shareSaveFailureReasons) && !(code in NOT_FROM_SHARE_SAVE),
    );
    expect(missing).toEqual([]);
    expect(clipboard.shareSaveFailureReasons.share_restore_own).toBe(shareErrors["share.restore_own"]);
  });
});
