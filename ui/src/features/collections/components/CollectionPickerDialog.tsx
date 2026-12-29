import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Button, Checkbox, Dialog, FieldShell, Icon, InlineNotice, Input, syncRecentCollections } from "../../../components";
import { dispatchCollectionMembershipChanged } from "../../../components/collectionMembershipEvents";
import type { CollectionNode, CollectionsPort } from "../../../domain/collections";
import { isOutcomeUnknownError, isTimeoutError, parsePortError } from "../../../domain/portError";
import { useStepAsideNotice, type StepAsideNotice } from "../../../components/feedback/useStepAsideNotice";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

export interface CollectionPickerSubmission {
  entryIds: string[];
  tree: CollectionNode[];
  changes: Record<string, boolean>;
  sessionId: string;
  accountKey: string;
  hostedInLibrary?: boolean;
}

interface Props {
  hostedInLibrary?: boolean;
  port: CollectionsPort;
  sessionId: string;
  accountKey?: string;
  entryIds: string[];
  initialChanges?: Record<string, boolean>;
  initialError?: string;
  onClose: () => void;
  onSaved?: (changedEntryIds: string[]) => void;
  onSubmit?: (submission: CollectionPickerSubmission) => void;
}

type Choice = "all" | "none" | "mixed";

export function collectionPickerSuccessMessage(
  tree: CollectionNode[],
  addIds: string[],
  removeIds: string[],
  hostedInLibrary = false,
): string {
  const t = collectionsCopy(hostedInLibrary);
  if (addIds.length === 1 && removeIds.length === 0) {
    const target = tree.find((node) => node.collectionId === addIds[0]);
    if (target) return t.addedOne(target.name);
  }
  return t.updatedNotice;
}

// reuse-ignore: async background membership save helper, not a BatchResultNotice banner
export async function runCollectionPickerSave({
  port,
  submission,
  notices,
  isCurrentSession,
  onSaved,
  onViewFailure,
}: {
  port: CollectionsPort;
  submission: CollectionPickerSubmission;
  notices: StepAsideNotice;
  isCurrentSession: (expectedSessionId: string) => boolean;
  onSaved?: (changedEntryIds: string[]) => void;
  onViewFailure?: (changes: Record<string, boolean>, errorMessage: string) => void;
}): Promise<void> {
  const t = collectionsCopy(submission.hostedInLibrary);
  const entries = Object.entries(submission.changes);
  const addIds = entries.filter(([, value]) => value).map(([id]) => id);
  const removeIds = entries.filter(([, value]) => !value).map(([id]) => id);
  const oneAddedName = addIds.length === 1 && removeIds.length === 0
    ? submission.tree.find((node) => node.collectionId === addIds[0])?.name
    : undefined;
  try {
    await port.setMemberships({
      expectedSessionId: submission.sessionId,
      entryIds: submission.entryIds,
      addCollectionIds: addIds,
      removeCollectionIds: removeIds,
    });
    if (!isCurrentSession(submission.sessionId)) return;
    syncRecentCollections(submission.accountKey, submission.tree, addIds);
    dispatchCollectionMembershipChanged();
    onSaved?.(addIds.length > 0 ? submission.entryIds : []);
    notices.succeed(collectionPickerSuccessMessage(submission.tree, addIds, removeIds, submission.hostedInLibrary));
  } catch (raw) {
    if (!isCurrentSession(submission.sessionId)) return;
    const parsed = parsePortError(raw, { code: "ipc_failed", messageKey: "ipc.failed" });
    const reason = resolveMessage(parsed.messageKey, t.saveFailedRetry);
    const unknown = isOutcomeUnknownError(parsed) || isTimeoutError(parsed);
    const message = unknown
      ? (oneAddedName ? t.saveUnknownOne(oneAddedName, reason) : t.saveUnknownMany(reason))
      : (oneAddedName ? t.saveFailedOne(oneAddedName, reason) : t.saveFailedMany(reason));
    const replaceKey = `collection-picker:${submission.entryIds.join(",")}`;
    let noticeId: number | undefined;
    noticeId = notices.attention({
      replaceKey,
      message,
      kind: unknown ? "partial" : "error",
      tone: unknown ? "warning" : "error",
      action: onViewFailure ? {
        label: zhCN.shell.app.view,
        onClick: () => {
          notices.dismiss(noticeId);
          onViewFailure(submission.changes, reason);
        },
      } : undefined,
    });
  }
}

export function CollectionPickerDialog({
  hostedInLibrary = false,
  port,
  sessionId,
  accountKey = sessionId,
  entryIds,
  initialChanges,
  initialError = "",
  onClose,
  onSaved,
  onSubmit,
}: Props) {
  const t = collectionsCopy(hostedInLibrary);
  const [tree, setTree] = useState<CollectionNode[]>([]);
  const [initial, setInitial] = useState<Record<string, Choice>>({});
  const [changes, setChanges] = useState<Record<string, boolean>>(() => initialChanges ? { ...initialChanges } : {});
  const [includedCounts, setIncludedCounts] = useState<Record<string, number>>({});
  const [query, setQuery] = useState("");
  const [name, setName] = useState("");
  const [loading, setLoading] = useState(true);
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState(initialError);
  const [highlightedId, setHighlightedId] = useState<string | null>(null);
  const submittedRef = useRef(false);
  const notices = useStepAsideNotice({ sessionId });

  useEffect(() => {
    let live = true;
    setLoading(true);
    Promise.all([
      port.listTree({ expectedSessionId: sessionId }),
      port.entryMemberships({ expectedSessionId: sessionId, entryIds }),
    ]).then(([nodes, memberships]) => {
      if (!live) return;
      const choices: Record<string, Choice> = {};
      const counts: Record<string, number> = {};
      for (const node of nodes) {
        const count = memberships.filter((entry) => entry.collectionIds.includes(node.collectionId)).length;
        counts[node.collectionId] = count;
        choices[node.collectionId] = count === 0 ? "none" : count === entryIds.length ? "all" : "mixed";
      }
      syncRecentCollections(accountKey, nodes);
      setTree(nodes);
      setInitial(choices);
      setIncludedCounts(counts);
      setLoading(false);
    }).catch(() => { if (live) { setError(t.loadFailedRetry); setLoading(false); } });
    return () => { live = false; };
  }, [port, sessionId, accountKey, entryIds]);

  const save = () => {
    if (loading || submittedRef.current) return;
    submittedRef.current = true;
    const submission: CollectionPickerSubmission = {
      entryIds,
      tree,
      changes: { ...changes },
      sessionId,
      accountKey,
      hostedInLibrary,
    };
    onClose();
    if (Object.keys(submission.changes).length === 0) return;
    if (onSubmit) {
      onSubmit(submission);
      return;
    }
    void runCollectionPickerSave({
      port,
      submission,
      notices,
      isCurrentSession: notices.isCurrentSession,
      onSaved,
    });
  };

  const create = async () => {
    if (!name.trim() || creating) return;
    setCreating(true);
    setError("");
    try {
      const node = await port.create({ expectedSessionId: sessionId, parentId: highlightedId, name: name.trim() });
      setTree((nodes) => [...nodes, node]);
      setInitial((old) => ({ ...old, [node.collectionId]: "none" }));
      setIncludedCounts((old) => ({ ...old, [node.collectionId]: 0 }));
      setChanges((old) => ({ ...old, [node.collectionId]: true }));
      setName("");
    } catch {
      setError(t.createFailedRetry);
    } finally {
      setCreating(false);
    }
  };

  const renderNodes = (parentId: string | null, depth: number): React.ReactNode => tree.filter((node) => node.parentId === parentId).map((node) => {
    const value = changes[node.collectionId];
    const mixed = value === undefined && initial[node.collectionId] === "mixed";
    const checked = value ?? initial[node.collectionId] === "all";
    const included = membershipsCount(node.collectionId);
    return <div key={node.collectionId}>
      {(!query || node.name.toLocaleLowerCase().includes(query.toLocaleLowerCase())) && <div className="mp-collection-picker-row" style={{ "--picker-indent": `${10 + depth * 20}px` } as CSSProperties} onFocus={() => setHighlightedId(node.collectionId)} onClick={() => setHighlightedId(node.collectionId)}>
        <Checkbox checked={checked} indeterminate={mixed} label={node.name}
          onChange={(next) => setChanges((old) => ({ ...old, [node.collectionId]: next }))}>
          <Icon name="collection" size={15} /><span>{node.name}</span>{included > 0 && <span className="mp-collection-picker-count" aria-label={t.includedLabel(included, entryIds.length)}>{t.includedLabel(included, entryIds.length)}</span>}
        </Checkbox>
      </div>}
      {renderNodes(node.collectionId, depth + 1)}
    </div>;
  });

  function membershipsCount(collectionId: string) {
    return includedCounts[collectionId] ?? 0;
  }

  return <Dialog open className="mp-collection-picker-dialog" labelledBy="collection-picker-title" onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="collection-picker-title">{t.pickerTitle}</h2></header>
    <div className="mp-dialog-body mp-collection-picker-body">
    <FieldShell variant="boxed" className="mp-collection-picker-search"><Icon name="search" size={15} /><Input variant="embedded" enterKeyHint="search" aria-label={t.searchLabel} placeholder={t.searchPlaceholder} value={query} onChange={(event) => setQuery(event.target.value)} /></FieldShell>
    <div className="mp-collection-picker-tree">{renderNodes(null, 0)}</div>
    <div className="mp-collection-picker-create"><Input placeholder={t.newCollectionPlaceholder} aria-label={t.newCollectionNameAria} value={name} enterKeyHint="done"
      onChange={(event) => setName(event.target.value)}
      onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing && !creating) { event.preventDefault(); void create(); } }} />
      <Button variant="secondary" size="sm" pending={creating} disabled={!name.trim() || loading} onClick={() => void create()}>{t.newCollection}</Button></div>
    {error && <InlineNotice tone="error" message={error} />}
    </div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onClose}>{t.cancel}</Button>
      <Button data-dialog-confirm variant="primary" onClick={save}>{t.done}</Button></footer>
  </Dialog>;
}
