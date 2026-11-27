import { describe, expect, it } from "vitest";
import { FolderScrollMemory } from "../../src/features/files/state/folderScrollMemory";

describe("FolderScrollMemory", () => {
  it("keeps independent root and folder positions with selection anchors", () => {
    const memory = new FolderScrollMemory("session-a");
    memory.remember(null, { scrollTop: 812.5, selectionAnchorId: "root-file" });
    memory.remember("photos", { scrollTop: 144, selectionAnchorId: "photo-7" });

    expect(memory.read(null)).toEqual({ scrollTop: 812.5, selectionAnchorId: "root-file" });
    expect(memory.read("photos")).toEqual({ scrollTop: 144, selectionAnchorId: "photo-7" });
  });

  it("clamps negative positions, returns copies, and clears at the session boundary", () => {
    const memory = new FolderScrollMemory("session-a");
    memory.remember(null, { scrollTop: -10, selectionAnchorId: null });
    const restored = memory.read(null)!;
    restored.scrollTop = 99;

    expect(memory.read(null)?.scrollTop).toBe(0);
    memory.switchSession("session-b");
    expect(memory.read(null)).toBeNull();
  });
});
