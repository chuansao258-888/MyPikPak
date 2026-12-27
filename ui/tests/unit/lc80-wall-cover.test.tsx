// @vitest-environment jsdom
import { act, cleanup, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { WorkSummary } from "../../src/domain/collectionWorks";
import { flush, libraryWork, mountLibrary } from "./support/libraryPage";

afterEach(cleanup);

const summary = (folderId: string, cover: string): WorkSummary => ({
  folderId, coverage: "complete", isWork: true, videoCount: 1, imageCount: 1, subtitleCount: 0, countsTruncated: false,
  cover: { entryId: cover, modifiedAt: null, source: "auto" }, firstVideoId: null, resume: null,
});
const poster = (folderId: string) => document.querySelector(`.mp-work-poster-wall [data-work-id="${folderId}"] img`)?.getAttribute("src");

it("lc80_the_wall_shows_the_new_cover_as_soon_as_the_folder_changed", async () => {
  const covers: Record<string, string> = { a: "a-old", b: "b-old" };
  let announce: (event: { parents: (string | null)[] }) => void = () => { throw new Error("the wall does not listen"); };
  const stop = vi.fn();
  const workSummaries = vi.fn(async ({ folderIds }: { folderIds: string[] }) => folderIds.map((id) => summary(id, covers[id]!)));
  const { unmount } = mountLibrary([libraryWork("a"), libraryWork("b")], {}, {
    requestThumbnailHandles: async ({ entries }: { entries: { entryId: string }[] }) => entries.map(({ entryId }) => ({ entryId, url: `https://thumb.invalid/${entryId}` })),
    subscribeChanges: (_input: unknown, onEvent: typeof announce) => { announce = onEvent; return stop; },
  }, { workSummaries });
  await flush();
  await waitFor(() => expect(poster("a")).toBe("https://thumb.invalid/a-old"));

  covers.a = "a-new";
  workSummaries.mockClear();
  act(() => announce({ parents: ["a", null, "elsewhere"] }));
  await waitFor(() => expect(poster("a")).toBe("https://thumb.invalid/a-new"));
  expect(poster("b")).toBe("https://thumb.invalid/b-old");
  // Only the changed work is read again.
  expect(workSummaries.mock.calls.map(([input]) => input.folderIds)).toEqual([["a"]]);

  unmount();
  expect(stop).toHaveBeenCalled();
});
