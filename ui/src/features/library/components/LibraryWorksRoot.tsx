import type { ReactNode } from "react";
import { SelectionActionBar, type SelectionAction } from "../../../components";
import type { DriveEntry } from "../../../domain/drive";
import type { LibraryFacetFilter, LibraryWork } from "../../../domain/library";
import type { WorkSummary } from "../../../domain/collectionWorks";
import type { CardDetails } from "../domain/cardDetails";
import { zhCN } from "../../../locales/zh-CN";
import { hasActiveLibraryFilter } from "../domain/facetQuery";
import { Shelf, type LibraryShelfSection } from "./Shelf";

interface Props {
  filter: LibraryFacetFilter;
  shelves: LibraryShelfSection[];
  summaries: Record<string, WorkSummary>;
  thumbnailUrls: ReadonlyMap<string, string>;
  cardDetails: Record<string, CardDetails>;
  selectedWorks: LibraryWork[];
  onOpen: (id: string) => void;
  selectFrom: (order: readonly string[]) => (id: string, modifiers: { additive: boolean; range: boolean }) => void;
  onContext: (entry: DriveEntry, anchor: HTMLElement, x: number, y: number) => void;
  selectionOpen: boolean;
  actionGroups: readonly (readonly SelectionAction[])[];
  wall: ReactNode;
}

// reuse-ignore: renders SelectionActionBar with the shelves and the wall; it does not replace it
export function LibraryWorksRoot({
  filter,
  shelves,
  summaries,
  thumbnailUrls,
  cardDetails,
  selectedWorks,
  onOpen,
  selectFrom,
  onContext,
  selectionOpen,
  actionGroups,
  wall,
}: Props) {
  return <>
    {!hasActiveLibraryFilter(filter) && shelves.length > 0 && (
      <div className="mp-library-shelves">
        {shelves.map((section) => <Shelf
          key={section.key}
          title={section.title}
          works={section.works}
          summaries={summaries}
          thumbnailUrls={thumbnailUrls}
          cardDetails={cardDetails}
          selectedIds={selectedWorks.map((work) => work.folderId)}
          onOpen={onOpen}
          onSelect={selectFrom(section.works.map((work) => work.folderId))}
          onContext={onContext}
        />)}
      </div>
    )}
    <SelectionActionBar menuLabel={zhCN.shell.components.selectionMenuLabel} open={selectionOpen} groups={actionGroups} showLabels />
    {wall}
  </>;
}
