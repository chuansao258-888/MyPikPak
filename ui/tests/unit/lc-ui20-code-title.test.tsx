// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { buildCardDetails } from "../../src/features/library/domain/cardDetails";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import type { LibraryWork, LibraryWorkDetail } from "../../src/domain/library";

afterEach(cleanup);

it("UI-20 leaves the code line out of a card when the title is the same code", () => {
  const works: LibraryWork[] = [
    { folderId: "plain", rootId: "r", state: "scraped", visible: true, code: "ABP-001", manualCode: null, title: null, folderName: "ABP-001", releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0 },
    { folderId: "titled", rootId: "r", state: "scraped", visible: true, code: "ABP-002", manualCode: null, title: "作品", folderName: "ABP-002", releaseDate: null, discoveredAtMs: 2, hasSubtitle: false, subtitleCount: 0 },
    { folderId: "named", rootId: "r", state: "scraped", visible: true, code: "ABP-003", manualCode: null, title: null, folderName: "我的作品", releaseDate: null, discoveredAtMs: 3, hasSubtitle: false, subtitleCount: 0 },
  ];
  const details = buildCardDetails(works, {});
  expect(details.plain?.displayTitle).toBe("ABP-001");
  expect(details.plain?.displayCode).toBeNull();
  expect(details.titled?.displayCode).toBe("ABP-002");
  expect(details.named?.displayCode).toBe("ABP-003");
});

it("UI-20 leaves the 番号 row out of the work page when it equals the heading", () => {
  const detail: LibraryWorkDetail = {
    folderId: "plain", code: "ABP-001", manualCode: null, title: null, originalTitle: null,
    releaseDate: null, runtimeMin: null, rating: null, plot: null, source: null, state: "scraped",
    actors: [], directors: [], tags: [], series: null, studio: null, label: null,
  };
  const props = { subtitleCount: 0, subtitleNames: [], thumbnailUrls: new Map<string, string>(), tagOptions: [], port: { tagsEdit: vi.fn() }, sessionId: "s", onOpenEntity: vi.fn(), onOpenTag: vi.fn() };
  const same = render(<MetadataSection detail={detail} displayTitle="ABP-001" {...props} />);
  expect(screen.queryByText("番号")).toBeNull();
  same.unmount();
  render(<MetadataSection detail={detail} displayTitle="别的标题" {...props} />);
  expect(screen.getByText("番号")).toBeInTheDocument();
});
