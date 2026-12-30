import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { dropThumbnailImage, isThumbnailImageKept, keepThumbnailImage } from "./thumbnailImageKeeper";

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
 * With `keep`, a picture that has loaded is held for the next visit (THC-B20)
 * and shown immediately without fading again (LC-138).
 */
export function useThumbImageState(
  url: string | null,
  onLoaded?: () => void,
  { keep = false }: { keep?: boolean } = {},
): ThumbImageState {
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
  // Read through a ref so that the returned callbacks keep their identity.
  const keptUrlRef = useRef<string | null>(null);
  keptUrlRef.current = keep ? url : null;
  const hold = useCallback(() => {
    if (keptUrlRef.current) keepThumbnailImage(keptUrlRef.current);
  }, []);

  useLayoutEffect(() => {
    setFailed(false);
    const img = imgRef.current;
    const complete = Boolean(url && img && img.complete && img.naturalWidth > 0);
    const kept = Boolean(keep && url && isThumbnailImageKept(url));
    if (complete || kept) {
      setLoaded(true);
      setCached(true);
      if (complete) {
        hold();
        fire();
      }
    } else {
      setLoaded(false);
      setCached(false);
    }
  }, [url, keep, fire, hold]);

  // LC-138: remove the fade class once it ends or is cancelled so hiding and
  // showing the page again never replays the animation.
  useEffect(() => {
    if (!loaded || cached) return;
    const img = imgRef.current;
    if (!img) return;
    const finishFade = () => setCached(true);
    img.addEventListener("animationend", finishFade);
    img.addEventListener("animationcancel", finishFade);
    return () => {
      img.removeEventListener("animationend", finishFade);
      img.removeEventListener("animationcancel", finishFade);
    };
  }, [loaded, cached, url]);

  const onLoad = useCallback(() => {
    setLoaded(true);
    hold();
    fire();
  }, [fire, hold]);

  const onError = useCallback(() => {
    setFailed(true);
    setLoaded(false);
    if (keptUrlRef.current) dropThumbnailImage(keptUrlRef.current);
  }, []);

  return { imgRef, loaded, cached, failed, onLoad, onError };
}
