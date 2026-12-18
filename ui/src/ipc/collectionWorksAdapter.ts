import { callIpc } from "./client";
import { commands } from "./commands";
import type { CollectionWorksPort } from "../domain/collectionWorks";
export type { CollectionWorksPort, WorkCover, WorkCoverage, WorkDetail, WorkResume, WorkSummary, WorkVideo } from "../domain/collectionWorks";

// COL-3: generated commands (bindings.ts) pass straight through, like collectionsAdapter.
export function createCollectionWorksAdapter(): CollectionWorksPort {
  return {
    workSummaries: (input) => callIpc("collection_work_summaries", () => commands.collectionWorkSummaries(input)),
    workDetail: (input) => callIpc("collection_work_detail", () => commands.collectionWorkDetail(input)),
    setWorkCover: (input) => callIpc("collection_set_work_cover", () => commands.collectionSetWorkCover(input)),
    workCoverImage: (input) => callIpc("collection_work_cover_image", () => commands.collectionWorkCoverImage(input)).then((handle) => ({ url: handle.url })),
  };
}
