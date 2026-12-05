import type { RenameRule } from "./rules";

interface RegexRequest {
  names: string[];
  rule: Extract<RenameRule, { kind: "replace" }>;
}

const workerScope = self as unknown as {
  onmessage: ((event: MessageEvent<RegexRequest>) => void) | null;
  postMessage(message: unknown): void;
};

workerScope.onmessage = ({ data }: MessageEvent<RegexRequest>) => {
  const { names, rule } = data;
  try {
    const pattern = new RegExp(rule.find, rule.caseSensitive ? "g" : "gi");
    workerScope.postMessage({ names: names.map((name) => name.replace(pattern, rule.replacement)) });
  } catch {
    workerScope.postMessage({ issue: "正则表达式无效" });
  }
};
