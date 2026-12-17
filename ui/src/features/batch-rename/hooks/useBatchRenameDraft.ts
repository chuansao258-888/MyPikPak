import { useEffect, useMemo, useRef, useState } from "react";
import type { BatchRenameOpenRequest, BatchRenamePort, BatchRunItem } from "../../../domain/batchRename";
import { zhCN } from "../../../locales/zh-CN";
import {
  applySynchronousRule,
  defaultRule,
  evaluateRuleInputIssues,
  MAX_BATCH_ITEMS,
  MAX_RULES,
  splitExtension,
  type RenameRule,
  type RenameRuleKind,
} from "../domain/rules";
import { evaluateRegexInWorker, RegexEvaluationError, type RegexEvaluator } from "../domain/regexEvaluator";
import { validateBatch, type SiblingLookup, type ValidatedRow } from "../domain/validate";

export type BatchRenamePreset = "clear-brackets" | "episode-number" | "find-replace";

export interface BatchRenameDraft {
  rules: RenameRule[];
  keepExtension: boolean;
  rows: ValidatedRow[];
  excludedIds: ReadonlySet<string>;
  manualNames: Readonly<Record<string, string>>;
  runItems: BatchRunItem[];
  errorCount: number;
  warningCount: number;
  readyCount: number;
  indexUnavailable: boolean;
  loadingSiblings: boolean;
  tooLarge: boolean;
  ruleIssues: Map<string, string>;
  evaluatingRules: boolean;
  moveRule(id: string, direction: -1 | 1): void;
  reorderRule(fromIndex: number, toIndex: number): void;
  addRule(kind: RenameRuleKind): string | null;
  applyPreset(preset: BatchRenamePreset): string | null;
  updateRule(id: string, patch: Partial<RenameRule>): void;
  removeRule(id: string): void;
  setKeepExtension(value: boolean): void;
  toggleExclude(entryId: string): void;
  setManualName(entryId: string, name: string | null): void;
  moveEntry(entryId: string, direction: -1 | 1): void;
  reorderEntry(fromIndex: number, toIndex: number): void;
}

interface Options {
  request: BatchRenameOpenRequest;
  port: BatchRenamePort | null;
  sessionId: string | null;
  regexEvaluator?: RegexEvaluator;
}

const REGEX_BATCH_BUDGET_MS = 300;

export function useBatchRenameDraft({ request, port, sessionId, regexEvaluator = evaluateRegexInWorker }: Options): BatchRenameDraft {
  const [rules, setRules] = useState<RenameRule[]>([]);
  const [keepExtension, setKeepExtension] = useState(true);
  const [order, setOrder] = useState<string[]>(() => request.entries.map((entry) => entry.id));
  const [excludedIds, setExcludedIds] = useState<Set<string>>(() => new Set());
  const [manualNames, setManualNames] = useState<Record<string, string>>({});
  const [siblings, setSiblings] = useState<{ loading: boolean; map: Map<string, SiblingLookup> | null }>({
    loading: false,
    map: null,
  });
  const [evaluated, setEvaluated] = useState<{ names: Map<string, string>; issues: Map<string, string>; pending: boolean }>({
    names: new Map(), issues: new Map(), pending: false,
  });
  const ruleSeq = useRef(0);
  const nextRuleId = () => `rule-${++ruleSeq.current}`;

  useEffect(() => {
    setRules([]);
    setKeepExtension(true);
    setOrder(request.entries.map((entry) => entry.id));
    setExcludedIds(new Set());
    setManualNames({});
  }, [request]);

  const tooLarge = request.entries.length > MAX_BATCH_ITEMS;

  useEffect(() => {
    let cancelled = false;
    const ids = request.entries.map((entry) => entry.id);
    if (!port || !sessionId || ids.length === 0 || tooLarge) {
      setSiblings({ loading: false, map: null });
      return;
    }
    setSiblings({ loading: true, map: null });
    port.siblingNames({ expectedSessionId: sessionId, entryIds: ids }).then(
      (rows) => {
        if (cancelled) return;
        const map = new Map<string, SiblingLookup>();
        for (const row of rows) map.set(row.entryId, { parentId: row.parentId, siblingNames: row.siblingNames });
        setSiblings({ loading: false, map });
      },
      () => {
        if (!cancelled) setSiblings({ loading: false, map: null });
      },
    );
    return () => { cancelled = true; };
  }, [request, port, sessionId, tooLarge]);

  const entriesById = useMemo(
    () => new Map(request.entries.map((entry) => [entry.id, entry])),
    [request],
  );
  const orderedEntries = useMemo(
    () => order.flatMap((id) => (entriesById.get(id) ? [entriesById.get(id)!] : [])),
    [order, entriesById],
  );

  useEffect(() => {
    let cancelled = false;
    const issues = evaluateRuleInputIssues(rules);
    const parts = orderedEntries.map((entry) => splitExtension(entry.name, keepExtension ? entry.kind : "folder"));
    let values = parts.map((part) => part.base);
    const started = globalThis.performance?.now?.() ?? Date.now();
    setEvaluated((current) => ({ ...current, pending: true }));
    void (async () => {
      for (const rule of rules) {
        if (issues.has(rule.id)) continue;
        if (rule.kind === "replace" && rule.regex) {
          const elapsed = (globalThis.performance?.now?.() ?? Date.now()) - started;
          const remaining = REGEX_BATCH_BUDGET_MS - elapsed;
          if (remaining <= 0) {
            issues.set(rule.id, zhCN.batchRename.issueRegexTooComplex);
            continue;
          }
          try {
            values = await regexEvaluator(values, rule, remaining);
          } catch (error) {
            issues.set(rule.id, error instanceof RegexEvaluationError ? error.message : zhCN.batchRename.issueRegexInvalid);
          }
        } else {
          values = values.map((value, index) => applySynchronousRule(value, rule, index));
        }
      }
      if (cancelled) return;
      setEvaluated({
        names: new Map(orderedEntries.map((entry, index) => [entry.id, `${values[index] ?? parts[index]?.base ?? entry.name}${parts[index]?.extension ?? ""}`])),
        issues,
        pending: false,
      });
    })();
    return () => { cancelled = true; };
  }, [rules, orderedEntries, keepExtension, regexEvaluator]);

  const ruleIssues = evaluated.issues;

  const validation = useMemo(() => validateBatch(
    orderedEntries.map((entry) => {
      const excluded = excludedIds.has(entry.id);
      const manual = manualNames[entry.id];
      const targetName = excluded ? entry.name : (manual ?? evaluated.names.get(entry.id) ?? entry.name);
      return {
        entry,
        originalName: entry.name,
        newName: targetName,
        parentId: entry.parentId,
      };
    }),
    siblings.map,
    siblings.loading,
  ), [orderedEntries, excludedIds, manualNames, evaluated.names, siblings.map, siblings.loading]);
  const rows: ValidatedRow[] = validation.rows;

  const runItems = useMemo<BatchRunItem[]>(() => validation.rows
    .filter((row) => row.status === "ready" && !excludedIds.has(row.entry.id))
    .map((row) => ({
      entryId: row.entry.id,
      originalName: row.originalName,
      newName: row.newName,
      parentId: row.parentId,
    })), [validation.rows, excludedIds]);

  return {
    rules,
    keepExtension,
    rows,
    excludedIds,
    manualNames,
    runItems,
    errorCount: validation.errorCount,
    warningCount: validation.warningCount,
    readyCount: validation.readyCount,
    indexUnavailable: validation.indexUnavailable && !siblings.loading,
    loadingSiblings: siblings.loading,
    tooLarge,
    ruleIssues,
    evaluatingRules: evaluated.pending,
    moveRule(id, direction) {
      setRules((current) => {
        const index = current.findIndex((rule) => rule.id === id);
        const target = index + direction;
        if (index < 0 || target < 0 || target >= current.length) return current;
        const next = [...current];
        [next[index], next[target]] = [next[target]!, next[index]!];
        return next;
      });
    },
    reorderRule(fromIndex, toIndex) {
      setRules((current) => {
        if (fromIndex < 0 || fromIndex >= current.length || toIndex < 0 || toIndex >= current.length) return current;
        const next = [...current];
        const [moved] = next.splice(fromIndex, 1);
        next.splice(toIndex, 0, moved!);
        return next;
      });
    },
    addRule(kind) {
      if (rules.length >= MAX_RULES) return null;
      const id = nextRuleId();
      setRules((current) => current.length >= MAX_RULES ? current : [...current, defaultRule(id, kind)]);
      return id;
    },
    applyPreset(preset) {
      const id = nextRuleId();
      if (preset === "clear-brackets") {
        setRules([{ id, kind: "delete", mode: "brackets", count: 0 }]);
        return id;
      }
      if (preset === "episode-number") {
        setRules([{ id, kind: "number", template: "S01E{n:2} - {name}", start: 1, step: 1 }]);
        return id;
      }
      setRules([defaultRule(id, "replace")]);
      return id;
    },
    updateRule(id, patch) {
      setRules((current) => current.map((rule) => (rule.id === id ? { ...rule, ...patch } as RenameRule : rule)));
    },
    removeRule(id) {
      setRules((current) => current.filter((rule) => rule.id !== id));
    },
    setKeepExtension,
    toggleExclude(entryId) {
      setExcludedIds((current) => {
        const next = new Set(current);
        if (next.has(entryId)) next.delete(entryId);
        else next.add(entryId);
        return next;
      });
    },
    setManualName(entryId, name) {
      setManualNames((current) => {
        const next = { ...current };
        if (name === null || name.trim().length === 0) delete next[entryId];
        else next[entryId] = name;
        return next;
      });
    },
    moveEntry(entryId, direction) {
      setOrder((current) => {
        const index = current.indexOf(entryId);
        const target = index + direction;
        if (index < 0 || target < 0 || target >= current.length) return current;
        const next = [...current];
        [next[index], next[target]] = [next[target]!, next[index]!];
        return next;
      });
    },
    reorderEntry(fromIndex, toIndex) {
      setOrder((current) => {
        if (fromIndex < 0 || fromIndex >= current.length || toIndex < 0 || toIndex >= current.length) return current;
        const next = [...current];
        const [moved] = next.splice(fromIndex, 1);
        next.splice(toIndex, 0, moved!);
        return next;
      });
    },
  };
}
