import { expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles } from "./guard-helpers";

it("LC-14 library display fallbacks never use folderId as text", () => {
  const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".ts", ".tsx"])
    .filter((file) => file.startsWith("features/library/")));
  const fallbackToId = /(?:\?\?|\|\||(?<!\w):)\s*(?:\w+\.)?folderId\b(?!\s*(?:===|!==))/;
  expect([...sources].flatMap(([file, source]) =>
    source.split("\n").filter((line) => fallbackToId.test(line)).map((line) => `${file}: ${line.trim()}`),
  )).toEqual([]);
});
