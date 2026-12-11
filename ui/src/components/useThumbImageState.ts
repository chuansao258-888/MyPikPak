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
export function useThumbImageState(url: string | null, onLoaded?: () => void): ThumbImageState {
  const imgRef = useRef<HTMLImageElement | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [cached, setCached] = useState(false);
  const [failed, setFailed] = useState(false);
  // THC-S16: consumers learn about a load even when the image was already
  // complete on mount (browser cache), so the upgrade watch never sees a
  // loaded tile as "pending".
  const onLoadedRef = useRef(onLoaded);
  onLoadedRef.current = onLoaded;
  const fire = useCallback(() => {
    onLoadedRef.current?.();
  }, []);

  useLayoutEffect(() => {
    setFailed(false);
    const img = imgRef.current;
    if (url && img && img.complete && img.naturalWidth > 0) {
      setLoaded(true);
      setCached(true);
      fire();
    } else {
      setLoaded(false);
      setCached(false);
    }
  }, [url, fire]);

  const onLoad = useCallback(() => {
    setLoaded(true);
    fire();
  }, [fire]);

  const onError = useCallback(() => {
    setFailed(true);
  }, []);

  return { imgRef, loaded, cached, failed, onLoad, onError };
}
