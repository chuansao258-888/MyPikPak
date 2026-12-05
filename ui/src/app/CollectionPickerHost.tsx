import { lazy, Suspense } from "react";
import type { CollectionsPort } from "../domain/collections";

const CollectionPickerDialog = lazy(() =>
  import("../features/collections").then((m) => ({ default: m.CollectionPickerDialog })),
);

interface CollectionPickerHostProps {
  port: CollectionsPort;
  sessionId: string;
  accountKey?: string;
  entryIds: string[];
  onClose(): void;
}

/** COL-R09: the single collections picker dialog instance, owned at the app
 * composition layer so Files and the search results share one picker. */
export function CollectionPickerHost({ port, sessionId, accountKey, entryIds, onClose }: CollectionPickerHostProps) {
  return (
    <Suspense fallback={null}>
      <CollectionPickerDialog port={port} sessionId={sessionId} accountKey={accountKey} entryIds={entryIds} onClose={onClose} />
    </Suspense>
  );
}
