import type { RenameRule } from "./rules";

export type RegexReplaceRule = Extract<RenameRule, { kind: "replace" }>;
export type RegexEvaluator = (names: readonly string[], rule: RegexReplaceRule, timeoutMs: number) => Promise<string[]>;

export class RegexEvaluationError extends Error {
  constructor(message: "正则表达式无效" | "表达式过于复杂") {
    super(message);
  }
}

export const evaluateRegexInWorker: RegexEvaluator = (names, rule, timeoutMs) => new Promise((resolve, reject) => {
  const worker = new Worker(new URL("./regexWorker.ts", import.meta.url), { type: "module" });
  const timer = setTimeout(() => {
    worker.terminate();
    reject(new RegexEvaluationError("表达式过于复杂"));
  }, timeoutMs);
  worker.onmessage = ({ data }: MessageEvent<{ names?: string[]; issue?: string }>) => {
    clearTimeout(timer);
    worker.terminate();
    if (data.issue) reject(new RegexEvaluationError("正则表达式无效"));
    else resolve(data.names ?? [...names]);
  };
  worker.onerror = () => {
    clearTimeout(timer);
    worker.terminate();
    reject(new RegexEvaluationError("正则表达式无效"));
  };
  worker.postMessage({ names: [...names], rule });
});
