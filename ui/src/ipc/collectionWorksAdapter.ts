import { callIpc } from "./client";
import { commands } from "./generated/bindings";
import type { CollectionWorksPort } from "../domain/collectionWorks";
export type { CollectionWorksPort, WorkCover, WorkCoverage, WorkDetail, WorkResume, WorkSummary, WorkVideo } from "../domain/collectionWorks";

// COL-3: generated commands (bindings.ts) pass straight through, like collectionsAdapter.
export function createCollectionWorksAdapter(): CollectionWorksPort {
  return {
    workSummaries: (input) => callIpc(() => commands.collectionWorkSummaries(input)),
    workDetail: (input) => callIpc(() => commands.collectionWorkDetail(input)),
    setWorkCover: (input) => callIpc(() => commands.collectionSetWorkCover(input)),
    workCoverImage: (input) => callIpc(() => commands.collectionWorkCoverImage(input)).then((handle) => ({ url: handle.url })),
  };
}
