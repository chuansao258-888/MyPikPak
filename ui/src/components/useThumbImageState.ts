import { useCallback, useLayoutEffect, useRef, useState, type RefObject } from "react";

export interface ThumbImageState {
  imgRef: RefObject<HTMLImageElement | null>;
  loaded: boolean;
  cached: boolean;
  failed: boolean;
  onLoad: () => void;
  onError: () => void;
}

/**
 * Tracks thumbnail load/error state while skipping the 140ms fade when the
 * browser already has the decoded image in cache on mount/URL change (THC-B05).
 */
export function useThumbImageState(url: string | null): ThumbImageState {
  const imgRef = useRef<HTMLImageElement | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [cached, setCached] = useState(false);
  const [failed, setFailed] = useState(false);

  useLayoutEffect(() => {
    setFailed(false);
    const img = imgRef.current;
    if (url && img && img.complete && img.naturalWidth > 0) {
      setLoaded(true);
      setCached(true);
    } else {
      setLoaded(false);
      setCached(false);
    }
  }, [url]);

  const onLoad = useCallback(() => {
    setLoaded(true);
  }, []);

  const onError = useCallback(() => {
    setFailed(true);
  }, []);

  return { imgRef, loaded, cached, failed, onLoad, onError };
}
