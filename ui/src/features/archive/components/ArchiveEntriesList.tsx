import { Checkbox, Icon, IconButton } from "../../../components";
import { useWindowedList } from "../../../components/useWindowedList";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import type { ArchiveEntry } from "../state/types";
import { archiveEntryName } from "../state/types";

const labels = zhCN.archive;

export function ArchiveEntriesList({ entries, selected, navigate, toggleEntry }: {
  entries: ArchiveEntry[];
  selected: Set<string>;
  navigate: (path: string | null) => void;
  toggleEntry: (path: string) => void;
}) {
  const windowed = useWindowedList(entries.length, 52);
  return (
    <div ref={windowed.ref} style={windowed.style} className="mp-archive-entries mp-glass-panel" role="list" aria-label={labels.listAria}>
      {entries.slice(windowed.start, windowed.end).map((entry) => {
        const name = archiveEntryName(entry.path);
        const checked = selected.has(entry.path);
        return (
          <div key={entry.path} role="listitem" className="mp-archive-entry"
            data-directory={entry.isDirectory ? "true" : "false"}
            onDoubleClick={() => {
              if (entry.isDirectory) navigate(entry.path);
            }}>
            <Checkbox
              checked={checked}
              label={checked ? labels.unselectItem(name) : labels.selectItem(name)}
              onChange={() => toggleEntry(entry.path)}
            />
            <span className={`mp-task-tile mp-tile-${entry.isDirectory ? "folder" : "doc"}`} aria-hidden="true">
              <Icon name={entry.isDirectory ? "folder" : "doc"} size={16} />
            </span>
            <button type="button" className="mp-archive-entry-name mp-press"
              onClick={() => {
                if (entry.isDirectory) navigate(entry.path);
                else toggleEntry(entry.path);
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter" && entry.isDirectory) {
                  event.preventDefault();
                  navigate(entry.path);
                }
              }}>
              <span title={name}>{name}</span>
              <small>
                {entry.isDirectory ? labels.directory : formatByteSize(entry.sizeBytes, "file", "—")}
              </small>
            </button>
            {entry.isDirectory ? (
              <IconButton size="sm" className="mp-archive-open mp-press" label={labels.openDir(name)}
                onClick={() => navigate(entry.path)}>
                <Icon name="chevron-right" size={16} />
              </IconButton>
            ) : <span className="mp-archive-open-spacer" aria-hidden="true" />}
          </div>
        );
      })}
    </div>
  );
}
