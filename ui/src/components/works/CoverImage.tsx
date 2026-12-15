import { useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";

type Fit = "pending" | "fill" | "matted" | "hero";
interface ResolvedImage { src: string; fit: Exclude<Fit, "pending"> }

export interface CoverNaturalSize { width: number; height: number }

/** LUR2-1/R5: `hero` is the work page's natural-ratio cover — no blurred
 *  backdrop, the image is contained and the frame follows its own ratio.
 *  `onNaturalSize` reports every successfully loaded layer (thumbnail first,
 *  sharp original after) so the page can size its box from the last one. */
export function CoverImage({ src, className = "", placeholder, mode = "card", onLoad, onError, onNaturalSize }: {
  src?: string;
  className?: string;
  placeholder?: ReactNode;
  mode?: "card" | "hero";
  onLoad?: () => void;
  onError?: () => void;
  onNaturalSize?: (size: CoverNaturalSize) => void;
}) {
  const imageRef = useRef<HTMLImageElement>(null);
  const [resolvedImage, setResolvedImage] = useState<ResolvedImage | null>(null);
  // A failed src must not paint the browser's broken-image glyph over the
  // placeholder; the parent steps down or re-requests via onError.
  const [erroredSrc, setErroredSrc] = useState<string | null>(null);
  const fit: Fit = src !== undefined && resolvedImage?.src === src ? resolvedImage.fit : "pending";
  const resolveImageFit = (image: HTMLImageElement) => {
    if (!src || image.getAttribute("src") !== src || image.naturalWidth <= 0 || image.naturalHeight <= 0) return;
    const ratio = image.naturalWidth / image.naturalHeight;
    setResolvedImage({ src, fit: mode === "hero" ? "hero" : ratio >= 1.5 && ratio <= 2 ? "fill" : "matted" });
    onNaturalSize?.({ width: image.naturalWidth, height: image.naturalHeight });
  };

  useLayoutEffect(() => {
    const image = imageRef.current;
    if (image?.complete && image.naturalWidth > 0 && image.naturalHeight > 0) {
      resolveImageFit(image);
      onLoad?.();
    }
  }, [src, mode]);

  return <span className={`mp-cover-image ${className}`} data-cover-fit={fit}>
    {fit === "pending" && placeholder && <span className="mp-cover-placeholder">{placeholder}</span>}
    {src && src !== erroredSrc && <>
      {fit === "matted" && <img key={`backdrop:${src}`} className="mp-cover-backdrop" src={src} alt="" aria-hidden="true" />}
      <img key={`foreground:${src}`} ref={imageRef} className="mp-cover-foreground" src={src} alt="" onLoad={(event) => { resolveImageFit(event.currentTarget); onLoad?.(); }} onError={() => { setErroredSrc(src); onError?.(); }} />
    </>}
  </span>;
}
