import { useEffect, useState } from "react";
import { Button, Dialog, Icon, InlineNotice } from "../../../components";
import { dispatchCollectionMembershipChanged } from "../../../components/collectionMembershipEvents";
import type { CollectionNode, CollectionsPort } from "../../../domain/collections";
import { rememberRecentCollections } from "../../../components";

interface Props {
  port: CollectionsPort;
  sessionId: string;
  accountKey?: string;
  entryIds: string[];
  onClose: () => void;
  onSaved?: (changedEntryIds: string[]) => void;
}

type Choice = "all" | "none" | "mixed";

export function CollectionPickerDialog({ port, sessionId, accountKey = sessionId, entryIds, onClose, onSaved }: Props) {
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
      setTree(nodes); setInitial(choices); setIncludedCounts(counts); setPending(false);
    }).catch(() => { if (live) { setError("无法加载合集，请重试"); setPending(false); } });
    return () => { live = false; };
  }, [port, sessionId, entryIds]);

  const save = async () => {
    setPending(true); setError("");
    try {
      const entries = Object.entries(changes);
      await port.setMemberships({ expectedSessionId: sessionId, entryIds,
        addCollectionIds: entries.filter(([, value]) => value).map(([id]) => id),
        removeCollectionIds: entries.filter(([, value]) => !value).map(([id]) => id) });
      rememberRecentCollections(accountKey, tree, entries.filter(([, value]) => value).map(([id]) => id));
      dispatchCollectionMembershipChanged();
      onSaved?.(entries.some(([, value]) => value) ? entryIds : []); onClose();
    } catch { setError("保存失败，请重试"); setPending(false); }
  };
  const create = async () => {
    if (!name.trim()) return;
    setPending(true); setError("");
    try {
      const node = await port.create({ expectedSessionId: sessionId, parentId: highlightedId, name: name.trim() });
      setTree((nodes) => [...nodes, node]); setInitial((old) => ({ ...old, [node.collectionId]: "none" }));
      setIncludedCounts((old) => ({ ...old, [node.collectionId]: 0 }));
      setChanges((old) => ({ ...old, [node.collectionId]: true })); setName("");
    } catch { setError("新建失败，请重试"); } finally { setPending(false); }
  };
  const renderNodes = (parentId: string | null, depth: number): React.ReactNode => tree.filter((node) => node.parentId === parentId).map((node) => {
    const value = changes[node.collectionId];
    const mixed = value === undefined && initial[node.collectionId] === "mixed";
    const checked = value ?? initial[node.collectionId] === "all";
    const included = membershipsCount(node.collectionId);
    return <div key={node.collectionId}>
      {(!query || node.name.toLocaleLowerCase().includes(query.toLocaleLowerCase())) && <label className="mp-collection-picker-row" style={{ paddingLeft: 10 + depth * 20 }} onFocus={() => setHighlightedId(node.collectionId)} onClick={() => setHighlightedId(node.collectionId)}>
        <input type="checkbox" checked={checked} ref={(element) => { if (element) element.indeterminate = mixed; }}
          onChange={(event) => setChanges((old) => ({ ...old, [node.collectionId]: event.target.checked }))} />
        <Icon name="collection" size={15} /><span>{node.name}</span>{included > 0 && <span className="mp-collection-picker-count" aria-label={`已含 ${included}/${entryIds.length}`}>已含 {included}/{entryIds.length}</span>}
      </label>}
      {renderNodes(node.collectionId, depth + 1)}
    </div>;
  });
  function membershipsCount(collectionId: string) {
    return includedCounts[collectionId] ?? 0;
  }
  return <Dialog open className="mp-collection-picker-dialog" labelledBy="collection-picker-title" pending={pending} onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="collection-picker-title">加入合集</h2></header>
    <div className="mp-dialog-body mp-collection-picker-body">
    <div className="mp-collection-picker-search"><Icon name="search" size={15} /><input aria-label="搜索合集" placeholder="搜索合集…" value={query} onChange={(event) => setQuery(event.target.value)} /></div>
    <div className="mp-collection-picker-tree">{renderNodes(null, 0)}</div>
    <div className="mp-collection-picker-create"><input placeholder="输入新合集名称…" aria-label="新合集名称" value={name} onChange={(event) => setName(event.target.value)} />
      <Button variant="secondary" size="sm" disabled={pending || !name.trim()} onClick={() => void create()}>新建合集</Button></div>
    {error && <InlineNotice tone="error" message={error} />}
    </div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onClose}>取消</Button>
      <Button variant="primary" disabled={pending} onClick={() => void save()}>完成</Button></footer>
  </Dialog>;
}
