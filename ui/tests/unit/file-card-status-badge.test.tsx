import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FileCard, type CollectionEntry } from "../../src/components/FileCard";

const baseEntry: CollectionEntry = {
  id: "badge-entry",
  name: "Badge entry",
  kind: "file",
  category: "image",
  sizeLabel: "1 MB",
  modifiedLabel: "2026/12/06",
};

function renderBadge(entry: CollectionEntry) {
  return render(
    <FileCard
      entry={entry}
      selected={false}
      metaText="1 MB"
      starredLabel="已加星标"
      pinnedLabel="已固定"
      pinnedStarredLabel="已固定，已加星标"
      onSelect={vi.fn()}
      onOpen={vi.fn()}
      onArrowNav={vi.fn()}
    />,
  );
}

describe("ICON-1 grid card status badge", () => {
  it("renders a star-only disc with its accessible name", () => {
    const { container } = renderBadge({ ...baseEntry, starred: true });
    const badge = screen.getByRole("img", { name: "已加星标" });
    expect(badge).toHaveClass("mp-file-card-status-badge");
    expect(badge).not.toHaveClass("mp-file-card-status-badge--combined");
    expect(badge.querySelectorAll("svg[data-icon]")).toHaveLength(1);
    expect(badge.querySelector('svg[data-icon="star"]')).toBeInTheDocument();
    expect(badge.querySelector('svg[data-icon="pin"]')).toBeNull();
    expect(container.querySelectorAll(".mp-file-card-status-badge")).toHaveLength(1);
  });

  it("renders a pin-only disc with its accessible name", () => {
    const { container } = renderBadge({ ...baseEntry, pinned: true });
    const badge = screen.getByRole("img", { name: "已固定" });
    expect(badge).not.toHaveClass("mp-file-card-status-badge--combined");
    expect(badge.querySelector('svg[data-icon="pin"]')).toBeInTheDocument();
    expect(badge.querySelector('svg[data-icon="star"]')).toBeNull();
    expect(container.querySelectorAll(".mp-file-card-status-badge")).toHaveLength(1);
  });

  it("renders pin then star in one capsule announced together", () => {
    const { container } = renderBadge({ ...baseEntry, pinned: true, starred: true });
    const badge = screen.getByRole("img", { name: "已固定，已加星标" });
    expect(badge).toHaveClass("mp-file-card-status-badge--combined");
    expect(Array.from(badge.querySelectorAll("svg[data-icon]"), (icon) => icon.getAttribute("data-icon")))
      .toEqual(["pin", "star"]);
    expect(container.querySelectorAll(".mp-file-card-status-badge")).toHaveLength(1);
  });
});
