import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, UI_ROOT, walkFiles } from "./guard-helpers";

// SPC "Gates": one Rust table of the server codes, one UI domain module of the
// page codes, and every place of the plan's table renders SpaceNotice.

const ROOT = path.resolve(UI_ROOT, "..");
const RUST_QUOTA_TABLE = "crates/provider-pikpak/src/transport/classify.rs";
const SERVER_CODES = [
  "file_space_not_enough",
  "monthly_upload_size_exceeded",
  "monthly_cloud_download_size_exceeded",
  "monthly_download_size_exceeded",
  "daily_download_size_exceeded",
  "task_daily_create_limit",
] as const;
const PAGE_MODULE = "domain/driveSpace.ts";
const PAGE_CODES = ["drive_space_full", "traffic_quota_reached", "daily_task_limit"] as const;
const SPACE_PLACES = [
  "features/cloud-downloads/dialogs/CloudCreateDialog.tsx",
  "features/cloud-downloads/CloudTasksPage.tsx",
  "features/shares/ExternalSharePage.tsx",
  "features/files/dialogs/BatchDialogs.tsx",
  "features/archive/ArchivePreviewPage.tsx",
  "features/archive/components/ArchiveConfirmPanel.tsx",
  "features/library/components/ScrapePanel.tsx",
  "features/library/components/ScrapeProgress.tsx",
  "features/library/components/MetadataSection.tsx",
  "features/trash/TrashPage.tsx",
] as const;

function serverCodeSites(sources: ReadonlyMap<string, string>): string[] {
  const sites: string[] = [];
  for (const [rel, source] of sources) {
    if (rel === RUST_QUOTA_TABLE) continue;
    if (SERVER_CODES.some((code) => source.includes(code))) sites.push(rel);
  }
  return sites.sort();
}

function pageCodeSites(sources: ReadonlyMap<string, string>): string[] {
  const sites: string[] = [];
  for (const [rel, source] of sources) {
    if (rel === PAGE_MODULE) continue;
    if (PAGE_CODES.some((code) => source.includes(code))) sites.push(rel);
  }
  return sites.sort();
}

function missingSpacePlaces(sources: ReadonlyMap<string, string>): string[] {
  return SPACE_PLACES.filter((rel) => {
    const source = sources.get(rel);
    return !source || !/<SpaceNotice\b/.test(source);
  });
}

function readCrateSources(): Map<string, string> {
  const out = new Map<string, string>();
  const crates = path.join(ROOT, "crates");
  for (const crate of fs.readdirSync(crates)) {
    const src = path.join(crates, crate, "src");
    if (!fs.existsSync(src)) continue;
    for (const rel of walkFiles(src, [".rs"])) {
      const abs = path.join(src, rel);
      out.set(path.relative(ROOT, abs).split(path.sep).join("/"), fs.readFileSync(abs, "utf8"));
    }
  }
  return out;
}

function readUiSources(): Map<string, string> {
  const out = new Map<string, string>();
  for (const rel of walkFiles(SRC_ROOT, [".ts", ".tsx"])) {
    const abs = path.join(SRC_ROOT, rel);
    out.set(rel, fs.readFileSync(abs, "utf8"));
  }
  return out;
}

describe("spc_space_gates", () => {
  it("spc_gate_server_codes_stand_in_one_rust_file", () => {
    const sources = readCrateSources();
    expect(serverCodeSites(sources)).toEqual([]);
    const table = sources.get(RUST_QUOTA_TABLE) ?? "";
    for (const code of SERVER_CODES) expect(table, code).toContain(code);
    expect(table).toContain("pub fn quota_refusal");
  });

  it("spc_gate_page_codes_stand_in_one_ui_domain_module", () => {
    const sources = readUiSources();
    expect(pageCodeSites(sources)).toEqual([]);
    const module = sources.get(PAGE_MODULE) ?? "";
    for (const code of PAGE_CODES) expect(module, code).toContain(code);
    expect(module).toContain("export function isSpaceFull");
    expect(module).toContain("export function spaceShortfall");
    expect(sources.get("components/SpaceNotice.tsx")).toContain("export function SpaceNotice");
  });

  it("spc_gate_every_place_of_the_table_uses_space_notice", () => {
    expect(missingSpacePlaces(readUiSources())).toEqual([]);
  });

  it("spc_gate_seeded_second_tables_and_missing_places_fail", () => {
    const rust = new Map([
      [RUST_QUOTA_TABLE, 'fn quota_refusal() { let _ = "file_space_not_enough"; }'],
      ["crates/core/src/second.rs", 'fn f() { let _ = "task_daily_create_limit"; }'],
    ]);
    expect(serverCodeSites(rust)).toEqual(["crates/core/src/second.rs"]);
    const ui = new Map<string, string>([
      [PAGE_MODULE, 'export const CODES = ["drive_space_full"];'],
      ["features/shares/Second.tsx", 'const code = "traffic_quota_reached";'],
      ["features/shares/ExternalSharePage.tsx", "const x = 1;"],
    ]);
    expect(pageCodeSites(ui)).toEqual(["features/shares/Second.tsx"]);
    expect(missingSpacePlaces(ui)).toContain("features/shares/ExternalSharePage.tsx");
  });
});
