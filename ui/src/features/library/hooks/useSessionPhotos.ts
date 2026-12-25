import { useCallback, useState } from "react";
import type { LibraryActorPhotoChange } from "../../../domain/library";
import { addSessionPhotos, type SessionPhotos } from "../domain/actorPhoto";

const NO_PHOTOS: SessionPhotos = new Map();

/** U6: one place for the photos of this session (the page is remounted per session). The actor list,
 *  the actor page and the cast of a work read it, so an answer from before a photo cannot hide it. */
export function useSessionPhotos() {
  const [photos, setPhotos] = useState(NO_PHOTOS);
  const add = useCallback((changes: readonly LibraryActorPhotoChange[]) => {
    setPhotos((known) => addSessionPhotos(known, changes));
  }, []);
  return { photos, add };
}
