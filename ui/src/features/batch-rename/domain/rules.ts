import { zhCN } from "../../../locales/zh-CN";

/** BRN-03/BRN-PR-11: pure rule engine. No React, no IPC. */

export type RenameRule =
  | { id: string; kind: "replace"; find: string; replacement: string; regex: boolean; caseSensitive: boolean }
  | { id: string; kind: "add"; position: "prefix" | "suffix"; text: string }
  | { id: string; kind: "number"; template: string; start: number; step: number }
  | { id: string; kind: "delete"; mode: "start" | "end" | "brackets"; count: number }
  | { id: string; kind: "case"; mode: "upper" | "lower" | "capitalize" };

export type RenameRuleKind = RenameRule["kind"];

export const MAX_RULES = 20;
export const MAX_REGEX_INPUT = 200;
export const MAX_BATCH_ITEMS = 500;

export interface ExtensionParts {
  base: string;
  extension: string;
}

/** Extension = last `.` (not first), 1–10 characters; folders never have one. */
export function splitExtension(name: string, kind: "folder" | "file"): ExtensionParts {
  if (kind === "folder") return { base: name, extension: "" };
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return { base: name, extension: "" };
  const extension = name.slice(dot);
  const length = extension.length - 1;
  if (length < 1 || length > 10) return { base: name, extension: "" };
  return { base: name.slice(0, dot), extension };
}

export function defaultRule(id: string, kind: RenameRuleKind): RenameRule {
  switch (kind) {
    case "replace": return { id, kind, find: "", replacement: "", regex: false, caseSensitive: true };
    case "add": return { id, kind, position: "suffix", text: "" };
    case "number": return { id, kind, template: "{name} {n}", start: 1, step: 1 };
    case "delete": return { id, kind, mode: "end", count: 3 };
    case "case": return { id, kind, mode: "lower" };
  }
}

export function ruleSummary(rule: RenameRule): string {
  const t = zhCN.batchRename;
  switch (rule.kind) {
    case "replace": return t.summaryReplace(rule.find, rule.replacement);
    case "add": return rule.position === "prefix" ? t.summaryAddPrefix(rule.text) : t.summaryAddSuffix(rule.text);
    case "number": return t.summaryNumber(rule.template, rule.start, rule.step);
    case "delete": return rule.mode === "brackets" ? t.summaryDeleteBrackets
      : rule.mode === "start" ? t.summaryDeleteStart(rule.count) : t.summaryDeleteEnd(rule.count);
    case "case": return rule.mode === "upper" ? t.summaryUpper : rule.mode === "lower" ? t.summaryLower : t.summaryCapitalize;
  }
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Empty and oversized inputs can be rejected without executing a pattern. */
export function evaluateRuleInputIssues(
  rules: readonly RenameRule[],
): Map<string, string> {
  const issues = new Map<string, string>();
  for (const rule of rules) {
    if (rule.kind !== "replace") continue;
    if (rule.find.length === 0) {
      issues.set(rule.id, zhCN.batchRename.issueFindEmpty);
      continue;
    }
    if (!rule.regex) continue;
    if (rule.find.length > MAX_REGEX_INPUT) {
      issues.set(rule.id, zhCN.batchRename.issueRegexTooLong);
      continue;
    }
  }
  return issues;
}

export function applySynchronousRule(
  name: string,
  rule: RenameRule,
  index: number,
  originalBaseName = name,
): string {
  switch (rule.kind) {
    case "replace": {
      if (rule.regex) return name;
      if (rule.find.length === 0) return name;
      if (rule.caseSensitive) return name.split(rule.find).join(rule.replacement);
      return name.replace(new RegExp(escapeRegExp(rule.find), "gi"), rule.replacement);
    }
    case "add":
      return rule.position === "prefix" ? `${rule.text}${name}` : `${name}${rule.text}`;
    case "number": {
      const value = Number.isFinite(rule.start) ? rule.start + index * (Number.isFinite(rule.step) ? rule.step : 1) : index + 1;
      const hasNumberPlaceholder = /\{n(?::\d+)?\}/.test(rule.template);
      const render = (width: number) => String(value).padStart(width, "0");
      const hasNamePlaceholder = /\{name\}/.test(rule.template);
      const template = rule.template.replace(/\{name\}/g, originalBaseName);
      if (!hasNumberPlaceholder) return `${hasNamePlaceholder ? template : `${name}${template}`}${render(0)}`;
      return template.replace(/\{n(?::(\d+))?\}/g, (_, width: string | undefined) => render(width ? Number(width) : 0));
    }
    case "delete": {
      if (rule.mode === "start") return name.slice(Math.max(0, rule.count));
      if (rule.mode === "end") return name.slice(0, Math.max(0, name.length - rule.count));
      return name.replace(/\[[^\]]*\]|\([^)]*\)|【[^】]*】|（[^）]*）/g, "");
    }
    case "case":
      return rule.mode === "upper" ? name.toUpperCase()
        : rule.mode === "lower" ? name.toLowerCase()
        : name.length > 0 ? name[0]!.toUpperCase() + name.slice(1) : name;
  }
}

export interface AppliedName {
  newName: string;
  base: string;
  extension: string;
}

/**
 * Apply rules to the main filename in list order. `keepExtension` keeps the
 * original extension untouched; numbering uses the preview row order.
 */
export function applyRules(
  originalName: string,
  kind: "folder" | "file",
  rules: readonly RenameRule[],
  index: number,
  keepExtension: boolean,
  invalidRuleIds: ReadonlySet<string>,
): AppliedName {
  const { base, extension } = keepExtension
    ? splitExtension(originalName, kind)
    : { base: originalName, extension: "" };
  let value = base;
  for (const rule of rules) {
    if (invalidRuleIds.has(rule.id)) continue;
    value = applySynchronousRule(value, rule, index, base);
  }
  return { newName: keepExtension ? `${value}${extension}` : value, base: value, extension };
}
