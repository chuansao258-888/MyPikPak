// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AppShell } from "../../src/components/AppShell";
import { IconButton } from "../../src/components/IconButton";
import { Spinner } from "../../src/components/Spinner";
import { ProgressBar } from "../../src/components/ProgressBar";
import { Button } from "../../src/components/Button";
import { PageHeader } from "../../src/components/PageHeader";
import { usePointerSpecular } from "../../src/components/usePointerSpecular";
import "../../src/components/styles/tokens.css";
import "../../src/components/styles/index.css";

afterEach(() => {
  cleanup();
  delete document.documentElement.dataset.reducedMotion;
  vi.restoreAllMocks();
});

function PointerTarget() {
  const specular = usePointerSpecular<HTMLDivElement>();
  return <div aria-label="specular" {...specular} />;
}

describe("shared UI primitives", () => {
  it("ru_03_icon_button_requires_label_and_exposes_tooltip_and_focusable_button", () => {
    // @ts-expect-error RU-03: accessible label is mandatory
    const missingLabel = <IconButton>i</IconButton>;
    expect(missingLabel).toBeDefined();
    render(<IconButton label="播放" shortcut="Space">▶</IconButton>);
    const button = screen.getByRole("button", { name: "播放" });
    expect(button).toHaveAttribute("title", "播放 (Space)");
    expect(button).toHaveClass("mp-icon-button--md");
  });

  it("ru_01_danger_tone_is_available_on_the_shared_button", () => {
    render(<Button tone="danger">Discard changes</Button>);
    expect(screen.getByRole("button", { name: "Discard changes" })).toHaveClass("mp-btn--danger-tone");
  });

  it("ru_04_page_header_composes_slots_and_hides_meta_during_loading_or_failure", () => {
    const { rerender } = render(<PageHeader title="Files" meta="7 个项目" tools={<button>Sort</button>} filters={<div>All</div>} />);
    expect(screen.getByRole("heading", { name: "Files" })).toBeVisible();
    expect(screen.getByText("7 个项目")).toBeVisible();
    expect(screen.getByText("Sort")).toBeVisible();
    expect(screen.getByText("All")).toBeVisible();
    rerender(<PageHeader title="Files" meta="7 个项目" metaState="loading" />);
    expect(screen.queryByText("7 个项目")).not.toBeInTheDocument();
    rerender(<PageHeader title="Files" meta="7 个项目" metaState="failed" />);
    expect(screen.queryByText("7 个项目")).not.toBeInTheDocument();
  });

  it("mo_03_spinner_and_progressbar_expose_loading_semantics", () => {
    render(<><Spinner size="lg" appearance="overlay" /><ProgressBar indeterminate label="下载中" /></>);
    expect(screen.getByRole("status", { name: "正在加载…" })).toHaveClass("mp-spinner--overlay", "mp-spinner--lg");
    expect(screen.getByRole("progressbar", { name: "下载中" })).toHaveClass("mp-progress--indeterminate");
  });

  it("mo_04_pointer_specular_coalesces_moves_into_one_frame_write", () => {
    let flush = () => {};
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => { flush = () => callback(16); return 1; });
    const { getByLabelText } = render(<PointerTarget />);
    const target = getByLabelText("specular");
    vi.spyOn(target, "getBoundingClientRect").mockReturnValue({ left: 10, top: 20 } as DOMRect);
    const write = vi.spyOn(target.style, "setProperty");
    fireEvent.pointerEnter(target);
    fireEvent.pointerMove(target, { clientX: 20, clientY: 30 });
    fireEvent.pointerMove(target, { clientX: 30, clientY: 40 });
    expect(window.requestAnimationFrame).toHaveBeenCalledTimes(1);
    flush();
    expect(write).toHaveBeenCalledTimes(2);
    expect(write).toHaveBeenNthCalledWith(1, "--mx", "20px");
    expect(write).toHaveBeenNthCalledWith(2, "--my", "20px");
  });

  it("mo_04_pointer_specular_skips_pointer_handlers_under_reduced_motion", () => {
    document.documentElement.dataset.reducedMotion = "true";
    const frame = vi.spyOn(window, "requestAnimationFrame");
    const { getByLabelText } = render(<PointerTarget />);
    const target = getByLabelText("specular");
    fireEvent.pointerEnter(target);
    fireEvent.pointerMove(target, { clientX: 20, clientY: 30 });
    expect(frame).not.toHaveBeenCalled();
  });

  it("mo_06_reduced_motion_global_keeps_shell_page_and_loading_static", () => {
    document.documentElement.dataset.reducedMotion = "true";
    const { container } = render(<AppShell wallpaperSrc="" brandName="PikPak" brandLogoSrc="" navAriaLabel="导航"
      toolbarAriaLabel="工具栏" navItems={[]} transitionKey="test">
      <main data-testid="page"><Spinner /><ProgressBar indeterminate /></main>
    </AppShell>);
    expect(screen.getByTestId("page")).toBeInTheDocument();
    const spinner = screen.getByRole("status");
    expect(spinner).toHaveClass("mp-spinner");
    expect(getComputedStyle(spinner).animationName).toBe("none");
    const infinite = [...container.querySelectorAll<HTMLElement>("*")]
      .filter((element) => getComputedStyle(element).animationIterationCount === "infinite");
    expect(infinite.every((element) => getComputedStyle(element).animationName === "mp-player-loading-pulse")).toBe(true);
  });
});
