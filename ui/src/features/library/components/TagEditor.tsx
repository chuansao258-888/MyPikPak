import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button, FieldShell, Icon, IconButton, Input } from "../../../components";
import type { LibraryEntityRef, LibraryFacetValue } from "../../../domain/library";
import { foldLibraryName } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

export interface CollapsedTags {
  visible: number;
  hidden: number;
}

/** Pure layout helper: two rows of chips, reserving one slot for +N and one for ＋. */
export function collapseTagCount(tops: number[], rowHeight: number, maxRows = 2): CollapsedTags {
  if (tops.length === 0) return { visible: 0, hidden: 0 };
  const limit = tops[0]! + rowHeight * maxRows;
  const fit = tops.filter((top) => top < limit).length;
  if (fit >= tops.length) return { visible: tops.length, hidden: 0 };
  const visible = Math.max(1, fit - 2);
  return { visible, hidden: tops.length - visible };
}

interface Props {
  tags: LibraryEntityRef[];
  suggestions: LibraryFacetValue[];
  onAdd: (name: string) => void;
  onRemove: (tag: LibraryEntityRef) => void;
  onOpenTag: (tag: LibraryEntityRef) => void;
  busy?: boolean;
}

export function TagEditor({ tags, suggestions, onAdd, onRemove, onOpenTag, busy = false }: Props) {
  const text = zhCN.library.metadata;
  const containerRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [layout, setLayout] = useState<CollapsedTags>({ visible: tags.length, hidden: 0 });
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState("");
  const [active, setActive] = useState(0);

  const measure = () => {
    const chips = Array.from(containerRef.current?.querySelectorAll<HTMLElement>("[data-tag-index]") ?? []);
    if (!chips.length) {
      setLayout({ visible: 0, hidden: 0 });
      return;
    }
    // A previous pass may have hidden trailing chips; unhide before measuring.
    chips.forEach((chip) => { chip.hidden = false; });
    const tops = chips.map((chip) => chip.offsetTop);
    const rowHeight = chips[0]!.offsetHeight || 26;
    setLayout(expanded ? { visible: tags.length, hidden: 0 } : collapseTagCount(tops, rowHeight));
  };
  useLayoutEffect(measure, [expanded, tags, tags.length]);
  useEffect(() => {
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  });

  useEffect(() => {
    if (editing) {
      inputRef.current?.focus();
    }
  }, [editing]);

  const folded = new Set(tags.map((tag) => foldLibraryName(tag.name)));
  const prefix = foldLibraryName(value);
  const options = suggestions
    .filter((item) => !folded.has(foldLibraryName(item.name)))
    .filter((item) => !prefix || foldLibraryName(item.name).startsWith(prefix))
    .slice(0, 6);
  const exact = suggestions.some((item) => foldLibraryName(item.name) === prefix && prefix.length > 0);
  const showNew = value.trim().length > 0 && !exact;

  const expand = () => {
    setExpanded(true);
  };
  const closeEditor = () => {
    setEditing(false);
    setValue("");
    setActive(0);
  };
  const commit = (name: string) => {
    const trimmed = name.trim();
    if (!trimmed) {
      closeEditor();
      return;
    }
    onAdd(trimmed);
    closeEditor();
  };
  const choose = (index: number) => {
    if (index < options.length) {
      commit(options[index]!.name);
    } else {
      commit(value);
    }
  };
  const collapsed = !expanded && layout.hidden > 0;
  const addButton = <IconButton size="sm" label={text.addAria} disabled={busy}
    onClick={() => { expand(); setEditing(true); }}><Icon name="plus" size={14} /></IconButton>;

  return <div className="mp-lib-tags" ref={containerRef}>
    {tags.map((tag, index) => <span key={tag.entityId} data-tag-index={index}
      className="mp-lib-tag" hidden={!expanded && index >= layout.visible}>
      <Button variant="ghost" size="sm" className="mp-lib-tag-name" onClick={() => tag.entityId > 0 && onOpenTag(tag)}>
        {tag.name}
      </Button>
      <IconButton size="sm" disabled={busy} label={text.removeTag(tag.name)}
        onClick={() => onRemove(tag)}><Icon name="x" size={12} /></IconButton>
    </span>)}
    {!collapsed && !expanded && !editing && addButton}
    {collapsed && <>
      <Button variant="ghost" size="sm" aria-label={text.moreAria(layout.hidden)}
        onFocus={expand} onClick={expand}>{text.more(layout.hidden)}</Button>
      <Button variant="ghost" size="sm" aria-label={text.addAria}
        onFocus={expand} onClick={() => { expand(); setEditing(true); }}>{text.addCompact}</Button>
    </>}
    {expanded && !editing && <Button variant="ghost" size="sm" disabled={busy}
      aria-label={text.addAria} onClick={() => setEditing(true)}>{text.add}</Button>}
    {expanded && <Button variant="ghost" size="sm" onClick={() => setExpanded(false)}>{text.collapse}</Button>}
    {editing && <span className="mp-lib-tag-input">
      <FieldShell variant="boxed"><Input ref={inputRef} variant="embedded" value={value} aria-label={text.placeholder} autoComplete="off"
        onChange={(event) => { setValue(event.target.value); setActive(0); }}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            closeEditor();
          } else if (event.key === "ArrowDown") {
            event.preventDefault();
            setActive((index) => Math.min(index + 1, options.length + (showNew ? 0 : -1)));
          } else if (event.key === "ArrowUp") {
            event.preventDefault();
            setActive((index) => Math.max(0, index - 1));
          } else if (event.key === "Enter") {
            event.preventDefault();
            choose(active);
          }
        }} /></FieldShell>
      {(options.length > 0 || showNew) && <ul className="mp-lib-tag-suggest mp-glass-menu" role="listbox" aria-label={text.placeholder}>
        {options.map((item, index) => <li key={item.entityId} role="option" aria-selected={index === active}
          className={index === active ? "is-active" : undefined}
          onMouseDown={(event) => { event.preventDefault(); commit(item.name); }}>
          {item.name}<em>{item.count}</em>
        </li>)}
        {showNew && <li role="option" aria-selected={active === options.length}
          className={active === options.length ? "is-active mp-lib-tag-new" : "mp-lib-tag-new"}
          onMouseDown={(event) => { event.preventDefault(); commit(value); }}>{text.newTag(value.trim())}</li>}
      </ul>}
    </span>}
  </div>;
}
