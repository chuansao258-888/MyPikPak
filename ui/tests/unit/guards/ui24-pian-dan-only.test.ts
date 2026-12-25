import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, walkFiles } from "./guard-helpers";

export function findWord(text: string, word: string): string[] {
  return text.split(/\r?\n/).flatMap((line, index) => line.includes(word) ? [`${index + 1}: ${line.trim()}`] : []);
}

describe("UI-24 the word 合集 never reaches the zh-CN locale", () => {
  it("flags a locale line that still says 合集", () => {
    expect(findWord('export const x = "加入合集";', "合集")).toEqual(['1: export const x = "加入合集";']);
  });

  it("every zh-CN locale file says 片单 only", () => {
    const files = walkFiles(SRC_ROOT, [".ts"]).filter((rel) => rel.startsWith("locales/zh-CN/"));
    expect(files.length).toBeGreaterThan(0);
    const hits = files.flatMap((rel) => {
      const text = fs.readFileSync(path.join(SRC_ROOT, rel), "utf8");
      return findWord(text, "合集").map((hit) => `${rel}:${hit}`);
    });
    expect(hits).toEqual([]);
  });
});
