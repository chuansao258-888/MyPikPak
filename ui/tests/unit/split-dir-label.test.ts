import { expect, test } from "vitest";
import { splitDirLabel } from "../../src/features/settings/splitDirLabel";

test("hdr_4_dir_label_split", () => {
  expect(splitDirLabel("D:\\a\\b\\照片")).toEqual({ head: "D:\\a\\b", tail: "\\照片" });
  expect(splitDirLabel("/home/u/dl")).toEqual({ head: "/home/u", tail: "/dl" });
  expect(splitDirLabel("downloads")).toEqual({ head: "", tail: "downloads" });
  // Choice: trailing separators stay in the tail, so the last real segment remains visible with them.
  expect(splitDirLabel("D:\\a\\b\\")).toEqual({ head: "D:\\a", tail: "\\b\\" });
});