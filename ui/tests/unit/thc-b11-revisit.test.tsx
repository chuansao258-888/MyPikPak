import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useThumbnails } from "../../src/features/files/hooks/useThumbnails";
import type { DrivePort } from "../../src/features/files/state/types";
import type { CollectionEntry } from "../../src/components";

it("thc_b11_revisit_folder_renders_cached_thumbs_first_render_no_request", async () => {
  const entry: CollectionEntry = {
    id: "photo", name: "photo.jpg", kind: "file", category: "image",
    sizeLabel: "1 KB", modifiedLabel: "today", modifiedAt: "2026-12-04T00:00:00Z",
  };
  const requestThumbnailHandles = vi.fn(async () => [{ entryId: entry.id, url: "thumb://photo" }]);
  const drivePort = { listDirectory: vi.fn(), requestThumbnailHandles } as unknown as DrivePort;
  const { result, rerender } = renderHook(
    ({ scope }) => useThumbnails({ sessionId: "b11-session", drivePort, scope }),
    { initialProps: { scope: 1 } },
  );
  await act(async () => { result.current.onVisibleEntriesChange([entry]); });
  expect(result.current.thumbnailUrls.get(entry.id)).toBe("thumb://photo");
  rerender({ scope: 2 });
  act(() => { result.current.onVisibleEntriesChange([]); });
  requestThumbnailHandles.mockClear();
  rerender({ scope: 1 });
  expect(result.current.thumbnailUrls.get(entry.id)).toBe("thumb://photo");
  expect(requestThumbnailHandles).not.toHaveBeenCalled();
});
