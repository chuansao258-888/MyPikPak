export interface FolderViewMemory {
  scrollTop: number;
  selectionAnchorId: string | null;
}

/** Session-local view memory. The store is intentionally not persisted across sign-in sessions. */
export class FolderScrollMemory {
  private sessionId: string;
  private readonly entries = new Map<string, FolderViewMemory>();

  constructor(sessionId: string) {
    this.sessionId = sessionId;
  }

  switchSession(sessionId: string): void {
    if (sessionId === this.sessionId) return;
    this.sessionId = sessionId;
    this.entries.clear();
  }

  remember(parentId: string | null, memory: FolderViewMemory): void {
    this.entries.set(parentId ?? "__root__", {
      scrollTop: Math.max(0, memory.scrollTop),
      selectionAnchorId: memory.selectionAnchorId,
    });
  }

  read(parentId: string | null): FolderViewMemory | null {
    const memory = this.entries.get(parentId ?? "__root__");
    return memory ? { ...memory } : null;
  }
}
