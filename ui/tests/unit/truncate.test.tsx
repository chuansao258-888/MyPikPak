import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Truncate } from "../../src/components/Truncate";

describe("uif_r19_truncate", () => {
  it("truncate_sets_title_always", () => {
    const { container, rerender } = render(<Truncate text="A very long work name" />);
    let element = container.firstElementChild as HTMLElement;
    expect(element.tagName).toBe("SPAN");
    expect(element.textContent).toBe("A very long work name");
    expect(element.className).toBe("mp-text-truncate");
    expect(element.getAttribute("title")).toBe("A very long work name");

    rerender(<Truncate as="h2" lines={2} className="mp-work-title" text="Two line title" />);
    element = container.firstElementChild as HTMLElement;
    expect(element.tagName).toBe("H2");
    expect(element.className).toBe("mp-text-clamp-2 mp-work-title");
    expect(element.getAttribute("title")).toBe("Two line title");

    rerender(<Truncate>Child text</Truncate>);
    element = container.firstElementChild as HTMLElement;
    expect(element.className).toBe("mp-text-truncate");
    expect(element.getAttribute("title")).toBe("Child text");

    rerender(<Truncate text="Visible" title="Full title" />);
    element = container.firstElementChild as HTMLElement;
    expect(element.getAttribute("title")).toBe("Full title");

    rerender(<Truncate text="" />);
    element = container.firstElementChild as HTMLElement;
    expect(element.hasAttribute("title")).toBe(true);
    expect(element.getAttribute("title")).toBe("");
  });

  it("truncate_part_variant_for_nested_children", () => {
    const { container } = render(
      <Truncate as="span" className="mp-cloud-row-text" title="Episode 1">
        <Truncate.Part as="span">Episode 1</Truncate.Part>
        <Truncate.Part as="small">1080p · 1.2 GB</Truncate.Part>
      </Truncate>,
    );
    const root = container.firstElementChild as HTMLElement;
    expect(root.className).toBe("mp-text-truncate mp-cloud-row-text");
    expect(root.getAttribute("title")).toBe("Episode 1");
    const name = root.querySelector("span") as HTMLElement;
    expect(name.className).toBe("mp-text-truncate");
    expect(name.getAttribute("title")).toBe("Episode 1");
    const meta = root.querySelector("small") as HTMLElement;
    expect(meta.className).toBe("mp-text-truncate");
    expect(meta.getAttribute("title")).toBe("1080p · 1.2 GB");

    const { container: nested } = render(
      <Truncate lines={2} title="Parent fallback">
        <Truncate.Part as="small" />
      </Truncate>,
    );
    const part = nested.querySelector("small") as HTMLElement;
    expect(part.className).toBe("mp-text-clamp-2");
    expect(part.getAttribute("title")).toBe("Parent fallback");
  });
});
