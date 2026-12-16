import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  evaluateSiteAllowlist,
  loadSiteAllowlistDir,
  normalizeSnippet,
  parseAllOpeningTags,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R30 / UIF-11: raw <img> lives only in `Thumb.tsx` and `CoverImage.tsx`;
// login wallpaper/logo and clipboard ambient images are frozen in the
// decorative site allowlist allowlists/r30-thumb/<folder>.json (shrink-only).

export const R30_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r30-thumb");
const RAW_IMAGE_ENTRY_FILES = new Set(["components/Thumb.tsx", "components/works/CoverImage.tsx"]);

function inScope(file: string): boolean {
  return file.endsWith(".tsx") && (file.startsWith("features/") || file.startsWith("components/"));
}

export function findR30Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!inScope(file) || RAW_IMAGE_ENTRY_FILES.has(file)) continue;
    const source = stripTsComments(raw);
    for (const tag of parseAllOpeningTags(source)) {
      if (tag.name !== "img") continue;
      violations.push({
        file,
        snippet: normalizeSnippet(source.slice(tag.start, tag.end + 1)),
        line: tag.line,
      });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR30Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".tsx"]);
  return findR30Violations(readSources(SRC_ROOT, files));
}

describe("uif_r30_thumb", () => {
  it("r30_seeded_violation_new_raw_img_fails_but_thumb_and_cover_pass", () => {
    const sample: SourceMap = new Map([
      ["features/demo/Demo.tsx", 'const raw = <img src={url} alt="" />; const ok = <Thumb src={url} kind="cover" />;'],
      ["components/works/CoverImage.tsx", '<img src={src} alt="" />'],
      ["components/Thumb.tsx", '<img src={src} alt="" />'],
      ["components/FileCard.tsx", '<img className="mp-file-thumb" src={url} alt="" />'],
    ]);
    const violations = findR30Violations(sample);
    expect(violations.map((v) => `${v.file}: ${v.snippet}`)).toEqual([
      'components/FileCard.tsx: <img className="mp-file-thumb" src={url} alt="" />',
      'features/demo/Demo.tsx: <img src={url} alt="" />',
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(2);
  });

  it("r30_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Demo.tsx", snippet: '<img src={old} alt="" />', reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      'stale allowlist entry features/demo/Demo.tsx: <img src={old} alt="" />',
    ]);
  });

  it("r30_thumb_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR30Violations(), loadSiteAllowlistDir(R30_ALLOWLIST))).toEqual([]);
  });
});
