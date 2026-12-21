/**
 * THC-S16c (diagnostic only): measures one "screen" of a grid view. A screen
 * starts at the view key change (t0); every thumbnail target that appears
 * within FIRST_SCREEN_WINDOW_MS of t0 is a first-screen tile. Exactly one
 * `first_screen ...` line is emitted per screen — when all its tiles loaded,
 * at FIRST_SCREEN_DEADLINE_MS, or when the key changes / the hook unmounts.
 * Counts and integers only: the line never carries ids or URLs (THC-B08).
 */

export const FIRST_SCREEN_WINDOW_MS = 1_000;
export const FIRST_SCREEN_DEADLINE_MS = 10_000;
/** A handle-loaded tile counts as "cached" when its onLoad fires this soon after the URL was set. */
export const FIRST_SCREEN_CACHED_MS = 150;

interface TileRecord {
  becameTargetAt: number;
  urlSetAt?: number;
  loadedAt?: number;
  direct?: boolean;
}

type FinishCause = "deadline" | "left" | "loaded";

const round = (value: number) => Math.max(0, Math.round(value));

/** Nearest-rank percentile over pre-rounded integer latencies. */
const percentile = (sorted: readonly number[], rank: number) =>
  sorted.length ? sorted[Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * rank))] : 0;

export class FirstScreenMeter {
  private active = false;
  private emitted = true;
  private t0 = 0;
  private tiles = new Map<string, TileRecord>();
  private deadline: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly onLine: (line: string) => void) {}

  /** Ends the current screen (emitting its line) and opens a fresh one at `now`. */
  startScreen(now: number) {
    this.finish("left");
    this.t0 = now;
    this.active = true;
    this.emitted = false;
    this.tiles.clear();
    this.deadline = setTimeout(() => {
      this.deadline = undefined;
      this.finish("deadline");
    }, FIRST_SCREEN_DEADLINE_MS);
  }

  /** Records targets that appear within the first-screen window of the current screen. */
  noteTargets(ids: Iterable<string>, now: number) {
    if (!this.active || now - this.t0 > FIRST_SCREEN_WINDOW_MS) return;
    for (const id of ids) {
      if (!this.tiles.has(id)) this.tiles.set(id, { becameTargetAt: now });
    }
  }

  /** Stamps the tile's URL issue time (the write that set its current URL). */
  noteUrlSet(id: string, now: number) {
    const tile = this.tiles.get(id);
    if (tile) tile.urlSetAt = now;
  }

  /** Called from the tile's img onLoad; an unknown (non-first-screen) tile is ignored. */
  noteLoad(id: string, direct: boolean, now: number) {
    const tile = this.tiles.get(id);
    if (!tile || tile.loadedAt !== undefined) return;
    tile.loadedAt = now;
    tile.direct = direct;
    if (this.active && this.tiles.size && [...this.tiles.values()].every((t) => t.loadedAt !== undefined)) {
      this.finish("loaded");
    }
  }

  /** Emits the screen's single line (once; suppressed while empty), disarming the deadline. */
  finish(cause: FinishCause = "left") {
    if (this.deadline !== undefined) {
      clearTimeout(this.deadline);
      this.deadline = undefined;
    }
    if (!this.active || this.emitted) return;
    this.emitted = true;
    if (!this.tiles.size) return;
    let loaded = 0;
    let direct = 0;
    let cached = 0;
    const latencies: number[] = [];
    for (const tile of this.tiles.values()) {
      if (tile.loadedAt === undefined) continue;
      loaded += 1;
      if (tile.direct) {
        direct += 1;
      } else if (tile.urlSetAt !== undefined && tile.loadedAt - tile.urlSetAt <= FIRST_SCREEN_CACHED_MS) {
        cached += 1;
      }
      latencies.push(round(tile.loadedAt - Math.max(this.t0, tile.becameTargetAt)));
    }
    latencies.sort((a, b) => a - b);
    const unloaded = this.tiles.size - loaded;
    const timeout = cause === "deadline" ? unloaded : 0;
    const left = cause === "left" ? unloaded : 0;
    this.onLine(
      `first_screen n=${this.tiles.size} loaded=${loaded} p50_ms=${percentile(latencies, 0.5)}` +
        ` p90_ms=${percentile(latencies, 0.9)} max_ms=${percentile(latencies, 1)}` +
        ` direct=${direct} cached=${cached} timeout=${timeout} left=${left}`,
    );
  }

  /** Emits the unfinished screen (if any) and tears down all timers. */
  dispose() {
    this.finish("left");
    this.active = false;
    if (this.deadline !== undefined) {
      clearTimeout(this.deadline);
      this.deadline = undefined;
    }
  }
}
