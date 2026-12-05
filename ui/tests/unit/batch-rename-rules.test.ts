import { expect, it, vi } from "vitest";
import {
  applyRules,
  defaultRule,
  evaluateRuleInputIssues,
  ruleSummary,
  splitExtension,
  type RenameRule,
} from "../../src/features/batch-rename/domain/rules";
import { validateBatch, validateNewName } from "../../src/features/batch-rename/domain/validate";
import { evaluateRegexInWorker } from "../../src/features/batch-rename/domain/regexEvaluator";

const replace = (find: string, replacement: string): RenameRule =>
  ({ id: "replace", kind: "replace", find, replacement, regex: false, caseSensitive: true });
const prefix = (text: string): RenameRule => ({ id: "prefix", kind: "add", position: "prefix", text });
const suffix = (text: string): RenameRule => ({ id: "suffix", kind: "add", position: "suffix", text });
const number = (template: string, start = 1, step = 1): RenameRule =>
  ({ id: "number", kind: "number", template, start, step });

it("brn_ux_01_numbering_default_keeps_name", () => {
  const rule = defaultRule("n", "number");
  expect(rule).toMatchObject({ kind: "number", template: "{name} {n}", start: 1, step: 1 });
  expect(applyRules("旅行.mp4", "file", [rule], 0, true, new Set()).newName).toBe("旅行 1.mp4");
  expect(applyRules("旅行.mp4", "file", [number("{name}")], 0, true, new Set()).newName).toBe("旅行1.mp4");
});

it("brn_ux_02_rule_summary_copy", () => {
  expect(ruleSummary(defaultRule("n", "number"))).toBe("编号 {name} {n}，从 1 起，步长 1");
});

it("brn_03_rules_apply_in_order", () => {
  const forward = applyRules("x.pdf", "file", [prefix("A"), replace("A", "B")], 0, true, new Set());
  expect(forward.newName).toBe("Bx.pdf");
  const reversed = applyRules("x.pdf", "file", [replace("A", "B"), prefix("A")], 0, true, new Set());
  expect(reversed.newName).toBe("Ax.pdf");
});

it("brn_03_keep_extension_rules", () => {
  expect(splitExtension("photo.JPG", "file")).toEqual({ base: "photo", extension: ".JPG" });
  expect(splitExtension("archive.tar.gz", "file")).toEqual({ base: "archive.tar", extension: ".gz" });
  expect(splitExtension(".hidden", "file")).toEqual({ base: ".hidden", extension: "" });
  expect(splitExtension("a.verylongextension", "file")).toEqual({ base: "a.verylongextension", extension: "" });
  expect(splitExtension("album.d", "folder")).toEqual({ base: "album.d", extension: "" });

  expect(applyRules("photo.JPG", "file", [replace("photo", "img")], 0, true, new Set()).newName)
    .toBe("img.JPG");
  // Turning the option off applies the rules to the complete name.
  expect(applyRules("photo.JPG", "file", [suffix("!")], 0, false, new Set()).newName)
    .toBe("photo.JPG!");
});

it("brn_03_invalid_regex_marks_rule", () => {
  const rule: RenameRule = { id: "bad", kind: "replace", find: "[", replacement: "x", regex: true, caseSensitive: true };
  expect(evaluateRuleInputIssues([rule])).toEqual(new Map());
  expect(applyRules("a.pdf", "file", [rule], 0, true, new Set([rule.id])).newName).toBe("a.pdf");
});

it("brn_03_numbering_template_and_padding", () => {
  expect(applyRules("a.jpg", "file", [number("图{n:2}")], 0, true, new Set()).newName).toBe("图01.jpg");
  expect(applyRules("a.jpg", "file", [number("图{n:2}")], 1, true, new Set()).newName).toBe("图02.jpg");
  expect(applyRules("a.jpg", "file", [number("{n}", 5, 5)], 2, true, new Set()).newName).toBe("15.jpg");
  // No placeholder: the number is appended to the end of the main name.
  expect(applyRules("a.jpg", "file", [number("_", 3, 2)], 1, true, new Set()).newName).toBe("a_5.jpg");
});

it("brn_03_pathological_regex_is_bounded", async () => {
  const catastrophic: RenameRule = {
    id: "evil", kind: "replace", find: "(a+)+$", replacement: "x", regex: true, caseSensitive: true,
  };
  const terminate = vi.fn();
  vi.stubGlobal("Worker", class {
    onmessage: ((event: MessageEvent) => void) | null = null;
    onerror: ((event: ErrorEvent) => void) | null = null;
    postMessage = vi.fn();
    terminate = terminate;
  });
  try {
    await expect(evaluateRegexInWorker([`${"a".repeat(48)}!`], catastrophic, 300))
      .rejects.toMatchObject({ message: "表达式过于复杂" });
    expect(terminate).toHaveBeenCalledTimes(1);
    expect(evaluateRuleInputIssues([catastrophic])).not.toHaveProperty("evil");
  } finally {
    vi.unstubAllGlobals();
  }
});

it("brn_05_validation_states", () => {
  expect(validateNewName(" ")).toBe("名称不能为空");
  expect(validateNewName(".")).toBe("名称不能为 . 或 ..");
  expect(validateNewName("a/b.txt")).toBe("名称不能包含 / \\ 或控制字符");
  expect(validateNewName("正常名称.txt")).toBeNull();

  const entry = (id: string, name: string) => ({ id, name, kind: "file" as const });
  const rows = [
    { entry: entry("a", "unchanged.txt"), originalName: "unchanged.txt", newName: "unchanged.txt" },
    { entry: entry("b", "b.txt"), originalName: "b.txt", newName: "  " },
    { entry: entry("c", "c.txt"), originalName: "c.txt", newName: "c-new.txt" },
  ];
  const validated = validateBatch(rows, new Map([
    ["a", { parentId: "p", siblingNames: [] }],
    ["b", { parentId: "p", siblingNames: [] }],
    ["c", { parentId: "p", siblingNames: [] }],
  ]));
  expect(validated.rows.map((row) => row.status)).toEqual(["unchanged", "error", "ready"]);
  expect(validated.errorCount).toBe(1);
  expect(validated.readyCount).toBe(1);
  expect(validated.indexUnavailable).toBe(false);
});

it("brn_05_conflict_within_batch_per_parent", () => {
  const rows = [
    { entry: { id: "a", name: "a.txt", kind: "file" as const }, originalName: "a.txt", newName: "same.txt" },
    { entry: { id: "b", name: "b.txt", kind: "file" as const }, originalName: "b.txt", newName: "same.txt" },
    { entry: { id: "c", name: "c.txt", kind: "file" as const }, originalName: "c.txt", newName: "same.txt" },
  ];
  const siblings = new Map([
    ["a", { parentId: "p1", siblingNames: [] }],
    ["b", { parentId: "p1", siblingNames: [] }],
    // Different parent: the same new name is fine.
    ["c", { parentId: "p2", siblingNames: [] }],
  ]);
  const validated = validateBatch(rows, siblings);
  expect(validated.rows.map((row) => row.status)).toEqual(["error", "error", "ready"]);
});

it("brn_05_conflict_with_existing_siblings", () => {
  const rows = [
    { entry: { id: "a", name: "a.txt", kind: "file" as const }, originalName: "a.txt", newName: "taken.txt" },
    { entry: { id: "b", name: "b.txt", kind: "file" as const }, originalName: "b.txt", newName: "Taken.txt" },
  ];
  const siblings = new Map([
    ["a", { parentId: "p", siblingNames: ["taken.txt"] }],
    ["b", { parentId: "p", siblingNames: ["taken.txt"] }],
  ]);
  const validated = validateBatch(rows, siblings);
  expect(validated.rows[0]?.status).toBe("error");
  expect(validated.rows[0]?.error).toBe("与同目录现有条目重名");
  expect(validated.rows[1]?.status).toBe("ready");
  expect(validated.rows[1]?.warning).toBe("仅大小写不同");
  expect(validated.errorCount).toBe(1);
  expect(validated.warningCount).toBe(1);
});
