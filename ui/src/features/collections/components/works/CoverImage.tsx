import { useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";

type Fit = "pending" | "fill" | "matted";
interface ResolvedImage { src: string; fit: Exclude<Fit, "pending"> }

export function CoverImage({ src, className = "", placeholder, onLoad, onError }: { src?: string; className?: string; placeholder?: ReactNode; onLoad?: () => void; onError?: () => void }) {
  const imageRef = useRef<HTMLImageElement>(null);
  const [resolvedImage, setResolvedImage] = useState<ResolvedImage | null>(null);
  // A failed src must not paint the browser's broken-image glyph over the
  // placeholder; the parent steps down or re-requests via onError.
  const [erroredSrc, setErroredSrc] = useState<string | null>(null);
  const fit: Fit = src !== undefined && resolvedImage?.src === src ? resolvedImage.fit : "pending";
  const resolveImageFit = (image: HTMLImageElement) => {
    if (!src || image.getAttribute("src") !== src || image.naturalWidth <= 0 || image.naturalHeight <= 0) return;
    const ratio = image.naturalWidth / image.naturalHeight;
    setResolvedImage({ src, fit: ratio >= 1.5 && ratio <= 2 ? "fill" : "matted" });
  };

  useLayoutEffect(() => {
    const image = imageRef.current;
    if (image?.complete && image.naturalWidth > 0 && image.naturalHeight > 0) {
      resolveImageFit(image);
      onLoad?.();
    }
  }, [src]);

  return <span className={`mp-cover-image ${className}`} data-cover-fit={fit}>
    {fit === "pending" && placeholder && <span className="mp-cover-placeholder">{placeholder}</span>}
    {src && src !== erroredSrc && <>
      {fit === "matted" && <img key={`backdrop:${src}`} className="mp-cover-backdrop" src={src} alt="" aria-hidden="true" />}
      <img key={`foreground:${src}`} ref={imageRef} className="mp-cover-foreground" src={src} alt="" onLoad={(event) => { resolveImageFit(event.currentTarget); onLoad?.(); }} onError={() => { setErroredSrc(src); onError?.(); }} />
    </>}
  </span>;
}
