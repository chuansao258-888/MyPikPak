import { useState, type MouseEvent } from "react";
import { ActionButton, Icon, IconButton, MenuItem, SelectionCircle } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { DriveMenu } from "../../../components/DriveMenu";
import { useWindowedList } from "../../../components/useWindowedList";
import { formatByteSize } from "../../../domain/format";
import { entryVisualForName } from "../../../domain/entryVisual";
import { zhCN } from "../../../locales/zh-CN";
import type { ArchiveEntry } from "../state/types";
import { archiveEntryName } from "../state/types";

const labels = zhCN.archive;

export function ArchiveEntriesList({ entries, selected, navigate, selectEntry, selectOnly, canExtract, onExtractSelected }: {
  entries: ArchiveEntry[];
  selected: Set<string>;
  navigate: (path: string | null) => void;
  /** CONS-R2 (CON-S-5): badge and body share one selection function; Shift ranges in display order. */
  selectEntry: (path: string, modifiers: { additive: boolean; range: boolean }) => void;
  /** CONS-R4 (CON-R-4): right-click on an unselected row selects only it. */
  selectOnly: (path: string) => void;
  canExtract: boolean;
  onExtractSelected: () => void;
}) {
  const windowed = useWindowedList(entries.length, 52);
  const [menu, setMenu] = useState<{ entry: ArchiveEntry; anchor: HTMLElement; x: number; y: number } | null>(null);
  const bodyClick = (event: MouseEvent<HTMLElement>, entry: ArchiveEntry) => {
    const modifiers = { additive: event.ctrlKey || event.metaKey, range: event.shiftKey };
    if (entry.isDirectory && !modifiers.additive && !modifiers.range) {
      navigate(entry.path);
      return;
    }
    selectEntry(entry.path, modifiers);
  };
  const openRowMenu = (event: MouseEvent<HTMLElement>, entry: ArchiveEntry) => {
    event.preventDefault();
    event.stopPropagation();
    if (!selected.has(entry.path)) selectOnly(entry.path);
    setMenu({ entry, anchor: event.currentTarget, x: event.clientX, y: event.clientY });
  };
  return (
    <div ref={windowed.ref} style={windowed.style} className="mp-archive-entries mp-glass-panel" role="list" aria-label={labels.listAria}>
      {entries.slice(windowed.start, windowed.end).map((entry) => {
        const name = archiveEntryName(entry.path);
        const checked = selected.has(entry.path);
        const visual = entryVisualForName(name, entry.isDirectory ? "folder" : "file");
        return (
          <div key={entry.path} role="listitem" className="mp-archive-entry"
            data-directory={entry.isDirectory ? "true" : "false"}
            data-selected={checked ? "true" : "false"}
            onDoubleClick={() => {
              if (entry.isDirectory) navigate(entry.path);
            }}
            onContextMenu={(event) => openRowMenu(event, entry)}>
            {/* SEL-R1/R4: the badge rides the 30 px icon tile with the path as entry id.
                CON-S-5: the badge forwards its modifiers to the same selectEntry as the body,
                so Shift ranges identically. Accessible item labels stay locale-driven. */}
            <span className="mp-selection-tile">
              <span className={`mp-task-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
                <Icon name={visual.icon} size={16} />
              </span>
              <SelectionCircle badge focusable entryId={entry.path} name={name}
                label={checked ? labels.unselectItem(name) : labels.selectItem(name)}
                selected={checked} onSelect={(id, modifiers) => selectEntry(id, modifiers)} />
            </span>
            <ActionButton intent="row" className="mp-archive-entry-name mp-press"
              onClick={(event) => bodyClick(event, entry)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && entry.isDirectory) {
                  event.preventDefault();
                  navigate(entry.path);
                }
              }}>
              <Truncate as="span" text={name} />
              <small>
                {entry.isDirectory ? labels.directory : formatByteSize(entry.sizeBytes, "file", "—")}
              </small>
            </ActionButton>
            {entry.isDirectory ? (
              <IconButton size="sm" tone="accent" className="mp-press" label={labels.openDir(name)}
                onClick={() => navigate(entry.path)}>
                <Icon name="chevron-right" size={16} />
              </IconButton>
            ) : <span className="mp-archive-open-spacer" aria-hidden="true" />}
          </div>
        );
      })}
      {menu ? (
        // CON-R-4 (CONS-R4): row menu mirrors the archive's existing buttons (打开 / 解压).
        <DriveMenu className="mp-context-menu" label={labels.entryMenuAria} anchor={menu.anchor}
          point={{ x: menu.x, y: menu.y }}
          onClose={(restore) => { if (restore) menu.anchor.focus({ preventScroll: true }); setMenu(null); }}>
          {menu.entry.isDirectory ? (
            <MenuItem onClick={() => { const p = menu.entry.path; setMenu(null); navigate(p); }}>
              <Icon name="folder-open" size={16} />{labels.openAction}
            </MenuItem>
          ) : null}
          {canExtract ? (
            <MenuItem onClick={() => { setMenu(null); onExtractSelected(); }}>
              <Icon name="archive" size={16} />{labels.extract}
            </MenuItem>
          ) : null}
        </DriveMenu>
      ) : null}
    </div>
  );
}
