import { useEffect, useMemo, useState } from "react";
import { ActionButton, Button, Dialog, Input } from "../../../components";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { InlineNotice } from "../../../components/InlineNotice";
import type { LibraryEntity, LibraryPort, LibraryTagMerge } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

const text = zhCN.library.metadata;

export function TagRenameDialog({ open, tag, port, sessionId, originElement, onClose, onSaved }: {
  open: boolean;
  tag: LibraryEntity | null;
  port: Pick<LibraryPort, "tagRename">;
  sessionId: string;
  originElement: HTMLElement | null;
  onClose: () => void;
  onSaved: (affected: number) => void;
}) {
  const [name, setName] = useState("");
  const [merge, setMerge] = useState<LibraryTagMerge | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (open && tag) {
      setName(tag.name);
      setMerge(null);
      setError("");
      setPending(false);
    }
  }, [open, tag]);

  const submit = async (confirmMerge: boolean) => {
    if (!tag || pending) return;
    setPending(true);
    setError("");
    try {
      const result = await port.tagRename({ expectedSessionId: sessionId, entityId: tag.entityId, name: name.trim() || tag.name, confirmMerge });
      if (result.mergeRequired) {
        setMerge(result.mergeRequired);
      } else {
        onSaved(result.affectedWorks);
      }
    } catch {
      setError(text.saveFailed);
    } finally {
      setPending(false);
    }
  };

  return <Dialog open={open} closeLabel={zhCN.common.close} title={text.renameTitle} originElement={originElement} onClose={onClose}
    footer={<>
      <Button variant="secondary" onClick={onClose}>{zhCN.library.scrape.cancel}</Button>
      <Button data-dialog-confirm variant="primary" pending={pending} disabled={!name.trim()}
        onClick={() => void submit(Boolean(merge))}>{merge ? text.mergeConfirm : text.renameTitle}</Button>
    </>}>
    <div className="mp-lib-tag-dialog">
      {merge ? <p>{text.mergeBody(tag?.name ?? "", merge.targetName, merge.targetWorkCount)}</p> : <>
        <label htmlFor="mp-lib-tag-name">{text.renameLabel}</label>
        <Input id="mp-lib-tag-name" value={name} autoFocus onChange={(event) => setName(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing && name.trim()) {
              event.preventDefault();
              void submit(false);
            }
          }} />
      </>}
      {error && <InlineNotice tone="error" message={error} />}
    </div>
  </Dialog>;
}

export function TagDeleteDialog({ open, tag, port, sessionId, originElement, onClose, onSaved }: {
  open: boolean;
  tag: LibraryEntity | null;
  port: Pick<LibraryPort, "tagDelete">;
  sessionId: string;
  originElement: HTMLElement | null;
  onClose: () => void;
  onSaved: (affected: number) => void;
}) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    if (open) {
      setPending(false);
      setError("");
    }
  }, [open]);
  const remove = async () => {
    if (!tag || pending) return;
    setPending(true);
    try {
      const result = await port.tagDelete({ expectedSessionId: sessionId, entityId: tag.entityId });
      onSaved(result.affectedWorks);
    } catch {
      setError(text.removeFailed);
    } finally {
      setPending(false);
    }
  };
  return <ConfirmDialog open={open} tier="destructive" title={text.deleteTitle}
    body={<div className="mp-lib-tag-dialog">
      <p>{tag ? text.deleteBody(tag.name, tag.count) : ""}</p>
      {error && <InlineNotice tone="error" message={error} />}
    </div>}
    confirmLabel={text.deleteConfirm} cancelLabel={zhCN.library.scrape.cancel}
    pending={pending} originElement={originElement} onClose={onClose} onConfirm={() => void remove()} />;
}

export interface BatchTagWork {
  folderId: string;
  name: string;
}

export function BatchTagDialog({ open, works, port, sessionId, tagOptions, originElement, onClose, onSaved }: {
  open: boolean;
  works: BatchTagWork[];
  port: Pick<LibraryPort, "workDetails" | "tagsEdit">;
  sessionId: string;
  tagOptions: Array<{ entityId: number; name: string }>;
  originElement: HTMLElement | null;
  onClose: () => void;
  onSaved: () => void;
}) {
  const [coverage, setCoverage] = useState<Map<number, { name: string; folders: Set<string> }>>(new Map());
  const [value, setValue] = useState("");
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const sequence = useMemo(() => ({ value: 0 }), []);

  useEffect(() => {
    if (!open || works.length === 0) return;
    let live = true;
    setError("");
    void port.workDetails({ expectedSessionId: sessionId, folderIds: works.map((work) => work.folderId) })
      .then((details) => {
        if (!live) return;
        const next = new Map<number, { name: string; folders: Set<string> }>();
        for (const detail of details) {
          for (const tag of detail.tags) {
            const entry = next.get(tag.entityId) ?? { name: tag.name, folders: new Set<string>() };
            entry.folders.add(detail.folderId);
            next.set(tag.entityId, entry);
          }
        }
        setCoverage(next);
      })
      .catch(() => { if (live) setError(zhCN.library.entities.loadFailed); });
    return () => { live = false; };
  }, [open, port, sessionId, works]);

  const edit = async (add: string[], remove: number[], optimistic: (next: Map<number, { name: string; folders: Set<string> }>) => void) => {
    setPending(true);
    setError("");
    const previous = new Map(coverage);
    const next = new Map(coverage);
    optimistic(next);
    setCoverage(next);
    try {
      const result = await port.tagsEdit({ expectedSessionId: sessionId, requestId: `batch-${Date.now()}-${++sequence.value}`, folderIds: works.map((work) => work.folderId), add, remove });
      const merged = new Map<number, { name: string; folders: Set<string> }>();
      for (const tag of result.tags) {
        merged.set(tag.entityId, { name: tag.name, folders: new Set(works.map((work) => work.folderId).slice(0, tag.workCount)) });
      }
      setCoverage(merged);
      onSaved();
    } catch {
      setCoverage(previous);
      setError(text.saveFailed);
    } finally {
      setPending(false);
    }
  };

  const add = () => {
    const name = value.trim();
    if (!name) return;
    const existing = tagOptions.find((tag) => tag.name.normalize("NFKC").toLocaleLowerCase() === name.normalize("NFKC").toLocaleLowerCase());
    const id = existing?.entityId ?? -Date.now();
    void edit([name], [], (next) => {
      next.set(id, { name, folders: new Set(works.map((work) => work.folderId)) });
    }).then(() => setValue(""));
  };

  const remove = (entityId: number) => {
    void edit([], [entityId], (next) => { next.delete(entityId); });
  };

  return <Dialog open={open} closeLabel={zhCN.common.close} title={text.batchTitle} originElement={originElement} onClose={onClose}
    footer={<Button variant="secondary" onClick={onClose}>{zhCN.library.scrape.close}</Button>}>
    <div className="mp-lib-tag-dialog mp-lib-batch-tags">
      <p>{text.batchHint(works.length)}</p>
      <div className="mp-lib-batch-add">
        <Input value={value} aria-label={text.placeholder} placeholder={text.placeholder}
          onChange={(event) => setValue(event.target.value)}
          onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); add(); } }} />
        <Button data-dialog-confirm variant="secondary" pending={pending} disabled={!value.trim()} onClick={add}>{text.batchAdd}</Button>
      </div>
      <ul role="list">
        {[...coverage.entries()].sort((a, b) => b[1].folders.size - a[1].folders.size || a[1].name.localeCompare(b[1].name)).map(([entityId, entry]) => (
          <li key={entityId}>
            <span className="mp-text-truncate" title={entry.name}>{entry.name}</span>
            <span className="mp-lib-batch-coverage">{entry.folders.size >= works.length ? text.coverageAll : text.coverage(entry.folders.size, works.length)}</span>
            <ActionButton intent="link" aria-label={text.batchRemove(entry.name)} disabled={pending}
              onClick={() => remove(entityId)}>×</ActionButton>
          </li>
        ))}
      </ul>
      {error && <InlineNotice tone="error" message={error} />}
    </div>
  </Dialog>;
}