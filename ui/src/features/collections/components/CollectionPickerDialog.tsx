import { useEffect, useState, type CSSProperties } from "react";
import { Button, Checkbox, Dialog, FieldShell, Icon, InlineNotice, Input } from "../../../components";
import { dispatchCollectionMembershipChanged } from "../../../components/collectionMembershipEvents";
import type { CollectionNode, CollectionsPort } from "../../../domain/collections";
import { syncRecentCollections } from "../../../components";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

interface Props {
  hostedInLibrary?: boolean;
  port: CollectionsPort;
  sessionId: string;
  accountKey?: string;
  entryIds: string[];
  onClose: () => void;
  onSaved?: (changedEntryIds: string[]) => void;
}

type Choice = "all" | "none" | "mixed";

export function CollectionPickerDialog({ hostedInLibrary = false, port, sessionId, accountKey = sessionId, entryIds, onClose, onSaved }: Props) {
  const t = collectionsCopy(hostedInLibrary);
  const [tree, setTree] = useState<CollectionNode[]>([]);
  const [initial, setInitial] = useState<Record<string, Choice>>({});
  const [changes, setChanges] = useState<Record<string, boolean>>({});
  const [includedCounts, setIncludedCounts] = useState<Record<string, number>>({});
  const [query, setQuery] = useState("");
  const [name, setName] = useState("");
  const [pending, setPending] = useState(true);
  const [error, setError] = useState("");
  const [highlightedId, setHighlightedId] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setPending(true);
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
      setTree(nodes); setInitial(choices); setIncludedCounts(counts); setPending(false);
    }).catch(() => { if (live) { setError(t.loadFailedRetry); setPending(false); } });
    return () => { live = false; };
  }, [port, sessionId, accountKey, entryIds]);

  const save = async () => {
    setPending(true); setError("");
    try {
      const entries = Object.entries(changes);
      await port.setMemberships({ expectedSessionId: sessionId, entryIds,
        addCollectionIds: entries.filter(([, value]) => value).map(([id]) => id),
        removeCollectionIds: entries.filter(([, value]) => !value).map(([id]) => id) });
      syncRecentCollections(accountKey, tree, entries.filter(([, value]) => value).map(([id]) => id));
      dispatchCollectionMembershipChanged();
      onSaved?.(entries.some(([, value]) => value) ? entryIds : []); onClose();
    } catch { setError(t.saveFailedRetry); setPending(false); }
  };
  const create = async () => {
    if (!name.trim()) return;
    setPending(true); setError("");
    try {
      const node = await port.create({ expectedSessionId: sessionId, parentId: highlightedId, name: name.trim() });
      setTree((nodes) => [...nodes, node]); setInitial((old) => ({ ...old, [node.collectionId]: "none" }));
      setIncludedCounts((old) => ({ ...old, [node.collectionId]: 0 }));
      setChanges((old) => ({ ...old, [node.collectionId]: true })); setName("");
    } catch { setError(t.createFailedRetry); } finally { setPending(false); }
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
  return <Dialog open className="mp-collection-picker-dialog" labelledBy="collection-picker-title" pending={pending} onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="collection-picker-title">{t.pickerTitle}</h2></header>
    <div className="mp-dialog-body mp-collection-picker-body">
    <FieldShell variant="boxed" className="mp-collection-picker-search"><Icon name="search" size={15} /><Input variant="embedded" enterKeyHint="search" aria-label={t.searchLabel} placeholder={t.searchPlaceholder} value={query} onChange={(event) => setQuery(event.target.value)} /></FieldShell>
    <div className="mp-collection-picker-tree">{renderNodes(null, 0)}</div>
    <div className="mp-collection-picker-create"><Input placeholder={t.newCollectionPlaceholder} aria-label={t.newCollectionNameAria} value={name} enterKeyHint="done"
      onChange={(event) => setName(event.target.value)}
      onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing && !pending) { event.preventDefault(); void create(); } }} />
      <Button variant="secondary" size="sm" pending={pending} disabled={!name.trim()} onClick={() => void create()}>{t.newCollection}</Button></div>
    {error && <InlineNotice tone="error" message={error} />}
    </div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onClose}>{t.cancel}</Button>
      <Button data-dialog-confirm variant="primary" pending={pending} onClick={() => void save()}>{t.done}</Button></footer>
  </Dialog>;
}
