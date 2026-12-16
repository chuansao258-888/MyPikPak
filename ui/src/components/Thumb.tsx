import type { CSSProperties, ReactNode } from "react";
import { useThumbImageState } from "./useThumbImageState";

export type ThumbKind = "thumb" | "cover" | "avatar";

export interface ThumbProps {
  src?: string | null;
  kind?: ThumbKind;
  fallback?: ReactNode;
  /** Cross-fade the image in with `--motion-duration-cover-crossfade` once loaded (skipped for cached images). */
  fade?: boolean;
  alt?: string;
  className?: string;
  loading?: "lazy" | "eager";
  decoding?: "async" | "sync" | "auto";
  onLoad?: () => void;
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
  fade = true,
  alt = "",
  className,
  loading = "lazy",
  decoding = "async",
  onLoad,
  onError,
}: ThumbProps) {
  const url = src ?? null;
  const thumb = useThumbImageState(url, onLoad);
  const failed = !url || thumb.failed;
  const imageStyle: CSSProperties = {
    opacity: thumb.loaded ? 1 : 0,
    ...(fade && !thumb.cached ? { transition: FADE_TRANSITION } : {}),
  };
  return (
    <span
      className={`mp-thumb mp-thumb--${kind}${className ? ` ${className}` : ""}`}
      data-thumb-kind={kind}
      data-thumb-state={failed ? "fallback" : thumb.loaded ? "loaded" : "loading"}
    >
      {failed ? fallback : (
        <img
          ref={thumb.imgRef}
          className="mp-thumb-img"
          src={url}
          alt={alt}
          loading={loading}
          decoding={decoding}
          style={imageStyle}
          onLoad={thumb.onLoad}
          onError={() => {
            thumb.onError();
            if (url) onError?.(url);
          }}
        />
      )}
    </span>
  );
}
