import type { LibraryEntity } from "../../../../domain/library";
import { entitySegment } from "../../../../domain/library";
import type { LibrarySegment } from "../useLibraryPrefs";
import type { LibraryNavEntry } from "./stack";
import { lastIndex } from "./stack";

/** R3: where a crumb goes. `truncate` cuts the stack to that index; `segment`
 *  builds the segment homepage; `entity` builds the entity page; `root` falls
 *  back to the 作品墙 when no wall entry is on the stack. */
export type LibraryTrailTarget =
  | { kind: "root" }
  | { kind: "truncate"; index: number }
  | { kind: "segment"; segment: LibrarySegment }
  | { kind: "entity"; entity: LibraryEntity };

export interface LibraryTrailCrumb {
  id: string;
  label: string;
  current: boolean;
  target: LibraryTrailTarget | null;
}

export interface TrailLabels {
  segment: (segment: LibrarySegment) => string;
  director: string;
  work: (folderId: string) => string;
  root: string;
}

const isRootLevel = (entry: LibraryNavEntry) => entry.kind === "wall" || entry.kind === "segment";

/** NAV-CR-9: 影库 is the stack's root entry (index 0, unfiltered) — never the
 *  nearest wall, which an R8 demotion may have left filtered. */
function rootCrumb(entries: readonly LibraryNavEntry[], labels: TrailLabels): LibraryTrailCrumb {
  const root = entries[0];
  return {
    id: "root",
    label: labels.root,
    current: false,
    target: root && isRootLevel(root) ? { kind: "truncate", index: 0 } : { kind: "root" },
  };
}

function segmentCrumb(
  entries: readonly LibraryNavEntry[],
  segment: LibrarySegment | null,
  before: number,
  labels: TrailLabels,
  options: { clickable: boolean },
): LibraryTrailCrumb {
  const label = segment ? labels.segment(segment) : labels.director;
  if (!options.clickable || !segment) {
    return { id: "segment", label, current: false, target: null };
  }
  const index = lastIndex(entries, (entry) => isRootLevel(entry) && entry.segment === segment, before);
  return {
    id: "segment",
    label,
    current: false,
    target: index >= 0 ? { kind: "truncate", index } : { kind: "segment", segment },
  };
}

/** LUR2-4/R3: 影库 / <segment> / <entity>? / <work>? from the stack alone, shaped
 *  like the approved demo: a work opened from the wall shows 影库 / <work>. */
export function libraryTrail(entries: readonly LibraryNavEntry[], labels: TrailLabels): LibraryTrailCrumb[] {
  const top = entries.at(-1);
  if (!top) return [];
  if (top.kind === "entity" && top.entityRef) {
    const segment = entitySegment(top.entityRef.kind);
    return [
      rootCrumb(entries, labels),
      segmentCrumb(entries, segment, entries.length - 1, labels, { clickable: segment !== null }),
      { id: `entity-${top.entityRef.entityId}`, label: top.entityRef.name, current: true, target: null },
    ];
  }
  if (top.kind !== "work") return [];

  const entityIndex = lastIndex(entries, (entry) => entry.kind === "entity", entries.length - 1);
  const work: LibraryTrailCrumb = {
    id: `work-${top.workId ?? ""}`,
    label: top.workId ? labels.work(top.workId) : "",
    current: true,
    target: null,
  };
  if (entityIndex < 0) return [rootCrumb(entries, labels), work];

  const entity = entries[entityIndex]?.entityRef;
  if (!entity) return [rootCrumb(entries, labels), work];
  const segment = entitySegment(entity.kind);
  return [
    rootCrumb(entries, labels),
    segmentCrumb(entries, segment, entityIndex, labels, { clickable: segment !== null }),
    { id: `entity-${entity.entityId}`, label: entity.name, current: false, target: { kind: "truncate", index: entityIndex } },
    work,
  ];
}
