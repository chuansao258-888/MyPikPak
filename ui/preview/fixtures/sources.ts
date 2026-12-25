import driveEntries from "../../../specs/fixtures/drive/entries.tsv?raw";
import archiveEntries from "../../../specs/fixtures/archive/entries.tsv?raw";
import cloudTasks from "../../../specs/fixtures/cloud/tasks.tsv?raw";
import trashItems from "../../../specs/fixtures/trash/items.tsv?raw";

/** Shared TSV fixture text for the preview; one module so unit tests can supply the same text. */
export const rawFixtures = {
  driveEntries,
  archiveEntries,
  cloudTasks,
  trashItems,
};
