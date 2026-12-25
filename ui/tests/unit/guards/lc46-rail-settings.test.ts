import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT } from "./guard-helpers";

function read(relative: string): string {
  return fs.readFileSync(path.join(SRC_ROOT, relative), "utf8");
}

/** LC-46: every action of the wide account card (open account, open settings) stays
 *  reachable in the narrow rail, and Ctrl+, opens the settings at every width. */
describe("LC-46 rail settings guard", () => {
  it("the account card renders the settings gear with an accessible name", () => {
    const card = read("components/AccountCard.tsx");
    const settingsButton = card.match(/<button[^>]*mp-sidebar-account-settings[^>]*>/);
    expect(settingsButton, "settings button markup").not.toBeNull();
    expect(settingsButton![0]).toContain("aria-label={settingsLabel}");
    expect(settingsButton![0]).toContain('type="button"');
    expect(card).toMatch(/onOpenSettings\?[\s\S]*?onOpenSettings\(event\.currentTarget\)/);
  });

  it("the narrow rail shows the gear at the 40 px navigation slot instead of hiding it", () => {
    const sidebar = read("components/styles/components/sidebar.css");
    const narrowStart = sidebar.indexOf("@media (max-width: 1120px)");
    expect(narrowStart).toBeGreaterThan(-1);
    const narrow = sidebar.slice(narrowStart, sidebar.indexOf("@media (forced-colors", narrowStart));
    expect(narrow).not.toMatch(/\.mp-sidebar-account-settings[^{}]*\{[^}]*display:\s*none/);
    expect(narrow).toMatch(/\.mp-sidebar-account-settings\s*\{[^}]*width:\s*40px/);
    expect(narrow).toMatch(/\.mp-sidebar-account-settings\s*\{[^}]*height:\s*40px/);
    // Placed directly above the account button in the rail column.
    expect(narrow).toMatch(/\.mp-sidebar-account\s*\{[^}]*flex-direction:\s*column-reverse/);
  });

  it("Ctrl+, opens the settings through the shared shortcut registry", () => {
    const app = read("app/App.tsx");
    expect(app).toMatch(/useShortcut\(\s*"app\.settings"\s*,\s*"mod\+,"/);
    expect(app).toMatch(/prefs\.openSettings\(origin\)/);
  });
});
