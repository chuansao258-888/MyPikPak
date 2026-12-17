import { useEffect, useRef, useState } from "react";
import type { DriveListInput, DriveListOutput, ImportLabels, ImportSearchInput, ImportSearchOutput } from "./useImportBrowser";
import { useImportBrowser } from "./useImportBrowser";
import { CollectionImportDialog } from "./CollectionImportDialog";
import { dispatchCollectionMembershipChanged } from "../collectionMembershipEvents";
import { useOptionalFeedback } from "../feedback";

export interface CollectionImportHostProps {
  open: boolean;
  port: { entryMemberships(input: { expectedSessionId: string; entryIds: string[] }): Promise<{ entryId: string; collectionIds: string[] }[]>; setMemberships(input: { expectedSessionId: string; entryIds: string[]; addCollectionIds: string[]; removeCollectionIds: string[] }): Promise<unknown> };
  listDirectory: (input: DriveListInput) => Promise<DriveListOutput>;
  searchDrive?: (input: ImportSearchInput) => Promise<ImportSearchOutput>;
  sessionId: string;
  accountKey: string;
  collection: { id: string; name: string };
  originElement?: HTMLElement | null;
  onClose: () => void;
  onImported: (entryIds: string[]) => void;
  publishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
  labels: ImportLabels;
}

function isDeletedCollection(error: unknown): boolean {
  const value = error instanceof Error ? error.message : typeof error === "string" ? error : JSON.stringify(error);
  return /collection[^\n]*(not.?found|missing|deleted)|not.?found|invalid_input/i.test(value);
}

export function CollectionImportHost({ open, port, listDirectory, searchDrive, sessionId, accountKey, collection, originElement, onClose, onImported, publishFeedback, labels }: CollectionImportHostProps) {
  const feedback = useOptionalFeedback();
  const publishError = (message: string) => {
    if (feedback) feedback.publish({ kind: "error", tone: "error", message, region: "app", replaceKey: "app-error" });
    else publishFeedback(message);
  };
  const browser = useImportBrowser({ open, port, listDirectory, searchDrive, sessionId, accountKey, collectionId: collection.id, labels });
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const sessionAtOpen = useRef({ sessionId, accountKey, collectionId: collection.id });
  const wasOpen = useRef(false);

  useEffect(() => {
    if (open && !wasOpen.current) { sessionAtOpen.current = { sessionId, accountKey, collectionId: collection.id }; setError(""); }
    if (open && wasOpen.current && (sessionAtOpen.current.sessionId !== sessionId || sessionAtOpen.current.accountKey !== accountKey || sessionAtOpen.current.collectionId !== collection.id)) onClose();
    wasOpen.current = open;
  }, [open, sessionId, accountKey, collection.id, onClose]);

  const submitImport = async () => {
    if (pending || !browser.selected.size) return;
    if (sessionAtOpen.current.sessionId !== sessionId || sessionAtOpen.current.accountKey !== accountKey || sessionAtOpen.current.collectionId !== collection.id) { onClose(); return; }
    const ids = [...browser.selected.keys()];
    setPending(true); setError("");
    try {
      await port.setMemberships({ expectedSessionId: sessionId, entryIds: ids, addCollectionIds: [collection.id], removeCollectionIds: [] });
      dispatchCollectionMembershipChanged();
      publishFeedback(labels.imported(ids.length), "check", { label: labels.undo, onClick: () => {
        void port.setMemberships({ expectedSessionId: sessionId, entryIds: ids, addCollectionIds: [], removeCollectionIds: [collection.id] })
          .then(() => dispatchCollectionMembershipChanged())
          .catch(() => publishError(labels.undoFailed));
      } });
      onImported(ids); onClose();
    } catch (caught) {
      if (isDeletedCollection(caught)) { publishError(labels.collectionGone); onClose(); }
      else setError(labels.importFailed);
    } finally { setPending(false); }
  };

  return <CollectionImportDialog open={open} collectionName={collection.name} browser={browser} originElement={originElement} pending={pending} error={error} onClose={onClose} onConfirm={() => void submitImport()} labels={labels} />;
}
