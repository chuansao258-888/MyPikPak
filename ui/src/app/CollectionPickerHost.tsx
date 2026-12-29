import { Suspense } from "react";
import type { CollectionsPort } from "../domain/collections";
import { runCollectionPickerSave, type CollectionPickerSubmission } from "../features/collections";
import { useStepAsideNotice, type StepAsidePublish } from "./hooks/useStepAsideNotice";
import { CollectionPickerDialog } from "./WorkspacePages/pageLoads";

export interface CollectionPickerRestore {
  changes: Record<string, boolean>;
  error: string;
}

interface CollectionPickerHostProps {
  port: CollectionsPort;
  sessionId: string;
  accountKey?: string;
  entryIds: string[];
  restore?: CollectionPickerRestore;
  onClose(): void;
  onReopen?: (entryIds: string[], restore?: CollectionPickerRestore) => void;
  onPublishFeedback?: StepAsidePublish;
  publishWhenFree?: StepAsidePublish;
}

/** COL-R09: the single collections picker dialog instance, owned at the app
 * composition layer so Files and the search results share one picker. */
export function CollectionPickerHost({
  port,
  sessionId,
  accountKey,
  entryIds,
  restore,
  onClose,
  onReopen,
  onPublishFeedback,
  publishWhenFree,
}: CollectionPickerHostProps) {
  const notices = useStepAsideNotice({ publishFeedback: onPublishFeedback, publishWhenFree, sessionId });

  const handleSubmit = (submission: CollectionPickerSubmission) => {
    void runCollectionPickerSave({
      port,
      submission,
      notices,
      isCurrentSession: notices.isCurrentSession,
      onViewFailure: onReopen
        ? (changes, errorMessage) => {
            onReopen(submission.entryIds, { changes, error: errorMessage });
          }
        : undefined,
    });
  };

  return (
    <Suspense fallback={null}>
      <CollectionPickerDialog
        port={port}
        sessionId={sessionId}
        accountKey={accountKey}
        entryIds={entryIds}
        initialChanges={restore?.changes}
        initialError={restore?.error}
        onClose={onClose}
        onSubmit={handleSubmit}
      />
    </Suspense>
  );
}
