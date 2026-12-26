import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, stripTsComments, walkFiles, type SourceMap } from "./guard-helpers";

// SCT-1/SCT-2/D6: 传输 has one state for its segments (`useTransferSegment`) and one host for its pages
// (`TransferPages`). 云下载 is a segment there: one mount, no route of its own, and the memoised pages
// compare the segment, or a change of it would not paint.

export function findSegmentGaps(sources: SourceMap): string[] {
  const gaps: string[] = [];
  const mounts: string[] = [];
  for (const [file, source] of sources) {
    const code = stripTsComments(source);
    for (const _ of code.matchAll(/<CloudTasksPage\b/g)) mounts.push(file);
    if (/\b(?:activePage|page|route|target)\s*[!=]==?\s*["']cloud["']|setActivePage\(\s*["']cloud["']/.test(code)) gaps.push(`${file}: a page "cloud"`);
    if (/type \w*(?:Route|NavigationTarget)\s*=[^;]*["']cloud["']/.test(code)) gaps.push(`${file}: a route "cloud"`);
    if (/\bsetQueueKind\b|\[\s*queueKind\s*,|\bonQueueChange\b/.test(code)) gaps.push(`${file}: a second state of the segment`);
  }
  if (mounts.length !== 1 || mounts[0] !== "app/WorkspacePages/TransferPages.tsx") gaps.push(`CloudTasksPage mounts: ${mounts.join(", ") || "none"}`);
  const compare = stripTsComments(sources.get("app/WorkspacePages/compare.ts") ?? "");
  if (!/prev\.transferSegment\s*!==\s*next\.transferSegment/.test(compare)) gaps.push("compare.ts: the segment is not compared");
  return gaps;
}

const HOST: [string, string] = ["app/WorkspacePages/TransferPages.tsx", "<CloudTasksPage port={p} />"];
const COMPARE: [string, string] = ["app/WorkspacePages/compare.ts", "if (prev.transferSegment !== next.transferSegment) return false;"];

describe("SCT transfer segments guard", () => {
  it("sct_1_2_guard_flags_a_second_mount_a_route_a_state_and_a_blind_compare", () => {
    expect(findSegmentGaps(new Map([HOST, COMPARE]))).toEqual([]);
    const withFile = (source: string) => findSegmentGaps(new Map([HOST, COMPARE, ["app/X.tsx", source]]));
    expect(withFile("<CloudTasksPage />")).toHaveLength(1);
    expect(withFile('export type AppRoute = "files" | "cloud";')).toHaveLength(1);
    expect(withFile('setActivePage("cloud")')).toHaveLength(1);
    expect(withFile('activePage === "cloud"')).toHaveLength(1);
    expect(withFile('const [queueKind, setQueueKind] = useState("download");')).toHaveLength(1);
    expect(withFile('// activePage === "cloud"')).toEqual([]);
    expect(findSegmentGaps(new Map([HOST]))).toHaveLength(1);
    expect(findSegmentGaps(new Map([COMPARE]))).toHaveLength(1);
  });

  it("sct_1_2_one_state_one_mount_no_cloud_route", () => {
    expect(findSegmentGaps(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".ts", ".tsx"])))).toEqual([]);
  });
});
