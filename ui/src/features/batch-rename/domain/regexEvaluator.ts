import { zhCN } from "../../../locales/zh-CN";
import type { RenameRule } from "./rules";

export type RegexReplaceRule = Extract<RenameRule, { kind: "replace" }>;
export type RegexEvaluator = (names: readonly string[], rule: RegexReplaceRule, timeoutMs: number) => Promise<string[]>;

export class RegexEvaluationError extends Error {
  constructor(message: string) {
    super(message);
  }
}

export const evaluateRegexInWorker: RegexEvaluator = (names, rule, timeoutMs) => new Promise((resolve, reject) => {
  const worker = new Worker(new URL("./regexWorker.ts", import.meta.url), { type: "module" });
  const timer = setTimeout(() => {
    worker.terminate();
    reject(new RegexEvaluationError(zhCN.batchRename.issueRegexTooComplex));
  }, timeoutMs);
  worker.onmessage = ({ data }: MessageEvent<{ names?: string[]; issue?: string }>) => {
    clearTimeout(timer);
    worker.terminate();
    if (data.issue) reject(new RegexEvaluationError(zhCN.batchRename.issueRegexInvalid));
    else resolve(data.names ?? [...names]);
  };
  worker.onerror = () => {
    clearTimeout(timer);
    worker.terminate();
    reject(new RegexEvaluationError(zhCN.batchRename.issueRegexInvalid));
  };
  worker.postMessage({ names: [...names], rule });
});
