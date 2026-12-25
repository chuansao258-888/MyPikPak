import { describe, expect, it } from "vitest";
import { createSidebarNavItems } from "../../../src/app/routes";

describe("UI-27 no two main navigation entries share an icon", () => {
  it("history has its own icon next to 最近添加's clock", () => {
    const items = createSidebarNavItems({
      activePage: "files",
      canListFacet: true,
      hasTransfers: true,
      transferBadge: 0,
      showTrash: true,
      canListShares: true,
      hasHistory: true,
      hasLibrary: true,
      hasCollections: true,
      hasPins: true,
      onFiles: () => undefined,
      onTransfers: () => undefined,
      onTrash: () => undefined,
      onNavigate: () => undefined,
    });
    const icons = items.map((item) => item.icon);
    expect(new Set(icons).size).toBe(icons.length);
    expect(items.find((item) => item.id === "history")?.icon).toBe("history");
    expect(items.find((item) => item.id === "recent")?.icon).toBe("clock");
  });
});
