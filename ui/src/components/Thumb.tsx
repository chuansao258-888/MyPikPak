import type { CSSProperties, ReactNode, SyntheticEvent } from "react";
import { useThumbImageState } from "./useThumbImageState";

export type ThumbKind = "thumb" | "cover" | "avatar";

export interface ThumbProps {
  src?: string | null;
  kind?: ThumbKind;
  fallback?: ReactNode;
  /** Shown in place of the picture until it has loaded (APH); the fallback stays for errors. */
  placeholder?: ReactNode;
  /** Cross-fade the image in with `--motion-duration-cover-crossfade` once loaded (skipped for cached images). */
  fade?: boolean;
  alt?: string;
  className?: string;
  /** Extra class on the inner `<img>` (e.g. viewer transform/animation classes). */
  imgClassName?: string;
  /** Inline style merged onto the inner `<img>` (for transform/fit overrides). */
  style?: CSSProperties;
  draggable?: boolean;
  /** Render `aria-hidden` on the inner `<img>` (decorative / superseded placeholder). */
  ariaHidden?: boolean;
  loading?: "lazy" | "eager";
  decoding?: "async" | "sync" | "auto";
  onLoad?: (naturalSize: { width: number; height: number }) => void;
  onError?: (src: string) => void;
}

const FADE_TRANSITION = "opacity var(--motion-duration-cover-crossfade) var(--motion-ease-standard)";

/**
 * Shared image/thumbnail entry point (R30): one `<img>` site with cover
 * cross-fade and an error/missing fallback instead of a broken glyph.
 */
// reuse-ignore: UIF R30 entry point Thumb (ui-foundation.md R); replaces raw <img> sites in Phase 2
export function Thumb({
  src,
  kind = "thumb",
  fallback = null,
  placeholder = null,
  fade = true,
  alt = "",
  className,
  imgClassName,
  style,
  draggable,
  ariaHidden,
  loading = "lazy",
  decoding = "async",
  onLoad,
  onError,
}: ThumbProps) {
  const url = src ?? null;
  const thumb = useThumbImageState(url);
  const failed = !url || thumb.failed;
  const imageStyle: CSSProperties = {
    opacity: thumb.loaded ? 1 : 0,
    ...(fade && !thumb.cached ? { transition: FADE_TRANSITION } : {}),
    ...style,
  };
  const handleLoad = (event: SyntheticEvent<HTMLImageElement>) => {
    thumb.onLoad();
    const target = event.currentTarget;
    onLoad?.({ width: target.naturalWidth, height: target.naturalHeight });
  };
  return (
    <span
      className={`mp-thumb mp-thumb--${kind}${className ? ` ${className}` : ""}`}
      data-thumb-kind={kind}
      data-thumb-state={failed ? "fallback" : thumb.loaded ? "loaded" : "loading"}
    >
      {failed ? fallback : (
        <>
          {!thumb.loaded && placeholder ? <span className="mp-thumb-placeholder">{placeholder}</span> : null}
          <img
          ref={thumb.imgRef}
          className={`mp-thumb-img${imgClassName ? ` ${imgClassName}` : ""}`}
          src={url}
          alt={alt}
          aria-hidden={ariaHidden || undefined}
          draggable={draggable}
          loading={loading}
          decoding={decoding}
          style={imageStyle}
          onLoad={handleLoad}
          onError={() => {
            thumb.onError();
            if (url) onError?.(url);
          }}
          />
        </>
      )}
    </span>
  );
}
