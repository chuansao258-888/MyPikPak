import { Button, Icon } from "../../../components";
import { LibrarySegments } from "./LibrarySegments";
import type { LibrarySegment } from "../hooks/useLibraryPrefs";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  selection?: React.ReactNode;
  onScrapeAll?: () => void;
  total: number;
  hasRoots: boolean;
  segment: LibrarySegment;
  onSegment: (segment: LibrarySegment) => void;
  onImport: () => void;
  onManage: (anchor: HTMLButtonElement) => void;
  manageExpanded: boolean;
}

/** LIB-B04 / LIB1A-F02 header: serif title + inline count, then tools and the
 *  compact segmented control on the same row. */
export function LibraryHeader({ selection, onScrapeAll, total, hasRoots, segment, onSegment, onImport, onManage, manageExpanded }: Props) {
  return (
    <header className="mp-library-header mp-cinema-header">
      <div className="mp-library-title-row">
        <h1>{zhCN.library.title}</h1>
        {hasRoots && <span className="mp-cinema-meta">{total.toLocaleString()} 部作品</span>}
        {selection}
      </div>
      <div className="mp-library-header-tools">
        {onScrapeAll && <Button onClick={onScrapeAll}>{zhCN.library.scrape.all}</Button>}
        <Button variant="secondary" onClick={onImport}>
          <Icon name="plus" size={16} />
          {zhCN.library.import}
        </Button>
        <button
          type="button"
          className="mp-icon-button"
          aria-label={zhCN.library.manageRoots}
          aria-haspopup="menu"
          aria-expanded={manageExpanded}
          onClick={(event) => onManage(event.currentTarget)}
        >
          <Icon name="ellipsis" />
        </button>
        <LibrarySegments value={segment} onChange={onSegment} />
      </div>
    </header>
  );
}
