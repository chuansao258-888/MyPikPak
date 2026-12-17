import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { PagedListFooter, type PagedListFooterProps } from "../../src/components";

const labels = {
  loadMore: "Load more",
  loadingMore: "Loading more…",
  appendError: "Failed to load the next page.",
  appendRetry: "Retry next page",
  appendStopped: "Duplicate cursor detected; paging stopped.",
  reload: "Reload",
};

function renderFooter(overrides: Partial<PagedListFooterProps> = {}) {
  const props: PagedListFooterProps = {
    hasMore: true,
    append: "idle",
    onLoadMore: vi.fn(),
    onReload: vi.fn(),
    labels,
    ...overrides,
  };
  return { ...render(<PagedListFooter {...props} />), props };
}

describe("paged_list_footer", () => {
  it("renders load-more only when hasMore", () => {
    const { rerender } = renderFooter({ hasMore: false });
    expect(screen.queryByRole("button", { name: labels.loadMore })).toBeNull();
    rerender(<PagedListFooter hasMore append="idle" onLoadMore={vi.fn()} onReload={vi.fn()} labels={labels} />);
    expect(screen.getByRole("button", { name: labels.loadMore })).toBeEnabled();
  });

  it("shows the pending load-more button while loading", () => {
    const { props } = renderFooter({ append: "loading" });
    const button = screen.getByRole("button", { name: labels.loadingMore });
    expect(button).toHaveAttribute("aria-busy", "true");
    expect(button).toBeDisabled();
    fireEvent.click(button);
    expect(props.onLoadMore).not.toHaveBeenCalled();
  });

  it("calls onRetry for the append error, defaulting to onLoadMore", () => {
    const onRetry = vi.fn();
    const { props, unmount } = renderFooter({ append: "error", onRetry });
    expect(screen.getByText(labels.appendError)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: labels.appendRetry }));
    expect(onRetry).toHaveBeenCalledTimes(1);
    expect(props.onLoadMore).not.toHaveBeenCalled();
    unmount();

    const onLoadMore = vi.fn();
    const fallback = renderFooter({ append: "error", onLoadMore });
    fireEvent.click(screen.getByRole("button", { name: labels.appendRetry }));
    expect(onLoadMore).toHaveBeenCalledTimes(1);
    expect(fallback.props.onLoadMore).toHaveBeenCalledTimes(1);
  });

  it("calls onReload for the stopped notice and honours reloadPending", () => {
    const { props, rerender } = renderFooter({ append: "stopped" });
    expect(screen.getByText(labels.appendStopped)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: labels.reload }));
    expect(props.onReload).toHaveBeenCalledTimes(1);

    rerender(<PagedListFooter hasMore append="stopped" onLoadMore={vi.fn()} onReload={props.onReload} reloadPending labels={labels} />);
    expect(screen.getByRole("button", { name: labels.reload })).toBeDisabled();
  });

  it("passes retrying to the inline error retry button", () => {
    renderFooter({ append: "error", retrying: true });
    expect(screen.getByRole("button", { name: labels.appendRetry })).toHaveAttribute("aria-busy", "true");
  });
});
