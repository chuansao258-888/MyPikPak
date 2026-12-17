import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Thumb } from "../../src/components/Thumb";

describe("Thumb (R30)", () => {
  it("thumb_falls_back_on_error", () => {
    const { container } = render(
      <Thumb src="http://mypikpak-thumb.localhost/a.jpg" kind="cover" fallback={<span data-testid="fallback">fallback</span>} />,
    );
    const img = container.querySelector("img");
    expect(img).not.toBeNull();
    expect(img).toHaveAttribute("src", "http://mypikpak-thumb.localhost/a.jpg");
    fireEvent.error(img!);
    expect(container.querySelector("img")).toBeNull();
    expect(screen.getByTestId("fallback")).toBeInTheDocument();
  });

  it("renders the fallback when src is missing", () => {
    const { container } = render(<Thumb fallback={<span data-testid="missing">missing</span>} />);
    expect(container.querySelector("img")).toBeNull();
    expect(screen.getByTestId("missing")).toBeInTheDocument();
  });

  it("thumb_fades_with_token", () => {
    const { container } = render(<Thumb src="http://mypikpak-thumb.localhost/b.jpg" fade />);
    const img = container.querySelector("img")!;
    expect(img.style.transition).toContain("var(--motion-duration-cover-crossfade)");
    expect(img.style.transition).toContain("var(--motion-ease-standard)");
    expect(img.style.opacity).toBe("0");
    fireEvent.load(img);
    expect(img.style.opacity).toBe("1");
  });

  it("skips the fade when fade is false", () => {
    const { container } = render(<Thumb src="http://mypikpak-thumb.localhost/c.jpg" fade={false} />);
    const img = container.querySelector("img")!;
    expect(img.style.transition).toBe("");
  });

  it("forwards img class, inline style, draggable, aria-hidden and natural size on load", () => {
    let natural: { width: number; height: number } | null = null;
    const { container } = render(
      <Thumb
        src="http://mypikpak-thumb.localhost/d.jpg"
        imgClassName="mp-viewer-image"
        className="viewer-wrap"
        style={{ transform: "scale(2)", opacity: undefined }}
        draggable={false}
        ariaHidden
        fade={false}
        onLoad={(size) => { natural = size; }}
      />,
    );
    const img = container.querySelector("img")!;
    expect(img.className).toContain("mp-thumb-img");
    expect(img.className).toContain("mp-viewer-image");
    expect(img.style.transform).toBe("scale(2)");
    expect(img.style.opacity).toBe("");
    expect(img).toHaveAttribute("draggable", "false");
    expect(img).toHaveAttribute("aria-hidden", "true");
    Object.defineProperties(img, {
      naturalWidth: { value: 1600, configurable: true },
      naturalHeight: { value: 900, configurable: true },
    });
    fireEvent.load(img);
    expect(natural).toEqual({ width: 1600, height: 900 });
  });
});
