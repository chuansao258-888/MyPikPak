import path from "node:path";
import { describe, expect, it } from "vitest";
import { findCallExpressions, readSources, SRC_ROOT, stripTsComments, walkFiles, type SourceMap } from "./guard-helpers";

// LC-47/LC-48 (live-check round 015): the panel of a page answers through one hook, `usePagePanel`.
// RCM-1/RCM-2: every page of the navigation registers its page menu. KBD-1: every page that offers
// 全选 hands the same scope to the hook, so Ctrl+A works wherever the focus is; the page keys are
// registered nowhere else, and no list opens a menu of its own for the space around its items.

/** Not pages of the workspace: the sign-in window and the clipboard pop-up. */
const OTHER_WINDOWS = new Set(["LoginPage", "ClipPopupView"]);

/** Every `<…Page>` / `<…View>` the application shell mounts. */
export function mountedPages(sources: SourceMap): string[] {
  const pages = new Set<string>();
  for (const [file, source] of sources) {
    if (!file.startsWith("app/") && file !== "features/search/components/SearchShell.tsx") continue;
    for (const [, name] of stripTsComments(source).matchAll(/<([A-Z]\w*(?:Page|View))\b/g)) if (!OTHER_WINDOWS.has(name!)) pages.add(name!);
  }
  return [...pages].sort();
}

function resolveImport(from: string, specifier: string, sources: SourceMap): string | undefined {
  const base = path.posix.join(path.posix.dirname(from), specifier);
  return [`${base}.tsx`, `${base}.ts`, `${base}/index.tsx`, `${base}/index.ts`].find((file) => sources.has(file));
}

/** The module of a page together with what it is built from inside its own feature. */
export function pageModules(page: string, sources: SourceMap): string[] {
  const home = [...sources].find(([file, source]) => file.startsWith("features/")
    && new RegExp(`export (?:default )?(?:function|const) ${page}\\b`).test(source))?.[0];
  if (!home) return [];
  const feature = home.split("/").slice(0, 2).join("/");
  const found = [home];
  for (const file of found) {
    for (const [, specifier] of sources.get(file)!.matchAll(/from "(\.[^"]+)"/g)) {
      const target = resolveImport(file, specifier!, sources);
      if (target?.startsWith(`${feature}/`) && !found.includes(target)) found.push(target);
    }
  }
  return found;
}

export function findPagePanelGaps(sources: SourceMap): string[] {
  const gaps: string[] = [];
  for (const page of mountedPages(sources)) {
    const modules = pageModules(page, sources).map((file) => stripTsComments(sources.get(file)!));
    if (modules.length === 0) gaps.push(`${page}: no module found`);
    const calls = modules.flatMap((source) => findCallExpressions(source, "usePagePanel"));
    if (modules.length > 0 && calls.length === 0) gaps.push(`${page}: registers no page menu (usePagePanel)`);
    const offersAll = modules.some((source) => /<SelectAllButton\b/.test(source));
    if (offersAll && !modules.some((source) => source.includes("selectAllCommand("))) gaps.push(`${page}: Ctrl+A does not follow its 全选 button (selectAllCommand)`);
  }
  for (const [file, source] of sources) {
    if (file.startsWith("components/page/") || file.startsWith("components/shortcuts/")) continue;
    if (/\bPAGE_KEYS\.\w+\.chords\b/.test(source)) gaps.push(`${file}: registers a page key beside usePagePanel`);
    if (/\b(?:onBlankContext|useBlankContextMenu)\b/.test(stripTsComments(source))) gaps.push(`${file}: a second path for the menu around the items`);
  }
  return gaps;
}

describe("LC-47/LC-48 page panel guard", () => {
  it("lc48_flags_a_page_without_menu_or_keys", () => {
    const shell: [string, string] = ["app/Shell.tsx", "export const S = () => <DemoPage />;"];
    const page = (body: string) => new Map([shell, ["features/demo/DemoPage.tsx", body]]);
    expect(findPagePanelGaps(page("export function DemoPage() { return null; }"))).toHaveLength(1);
    expect(findPagePanelGaps(page("export function DemoPage() { return <>{usePagePanel({ page })}<SelectAllButton /></>; }"))).toHaveLength(1);
    expect(findPagePanelGaps(page("export function DemoPage() { return <>{usePagePanel({ commands: [selectAllCommand({})] })}<SelectAllButton /></>; }"))).toEqual([]);
    expect(findPagePanelGaps(new Map([shell]))).toEqual(["DemoPage: no module found"]);
    const split = new Map([shell, ["features/demo/DemoPage.tsx", 'import { useMenu } from "./hooks/useMenu";\nexport function DemoPage() { return useMenu(); }'],
      ["features/demo/hooks/useMenu.ts", "export const useMenu = () => usePagePanel({});"]]);
    expect(findPagePanelGaps(split)).toEqual([]);
    expect(findPagePanelGaps(new Map([["features/a.tsx", "useShortcut('x', PAGE_KEYS.refresh.chords, run); <FileList onBlankContext={x} />"]]))).toHaveLength(2);
  });

  it("lc48_every_page_registers_its_panel", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".ts", ".tsx"]));
    expect(mountedPages(sources)).toEqual(expect.arrayContaining([
      "ArchivePreviewPage", "CloudTasksPage", "CollectionsPage", "DuplicatesView", "ExternalSharePage", "FilesPage",
      "HistoryPage", "LibraryPage", "PinnedEntriesPage", "SearchResultsPage", "SharesPage", "TransfersPage", "TrashPage",
    ]));
    expect(findPagePanelGaps(sources)).toEqual([]);
  });
});
