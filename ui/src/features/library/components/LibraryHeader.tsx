import { HeaderActionButton, Icon, IconButton, PageHeader } from "../../../components";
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

/** LIB-B28: shared PageHeader row — title, count, selection summary, segments
 *  (controls) and the import / scrape-all / manage tools. LIB-B01: the import
 *  action is hidden in the 片单 segment, which owns its own import trigger. */
export function LibraryHeader({ selection, onScrapeAll, total, hasRoots, segment, onSegment, onImport, onManage, manageExpanded }: Props) {
  return (
    <PageHeader
      title={zhCN.library.title}
      meta={hasRoots ? zhCN.library.ui.worksCount(total) : undefined}
      rightSlot={selection}
      controls={<LibrarySegments value={segment} onChange={onSegment} />}
      tools={<>
        {segment !== "collections" && (
          <HeaderActionButton onClick={onImport}>
            <Icon name="plus" size={16} />
            {zhCN.library.import}
          </HeaderActionButton>
        )}
        {onScrapeAll && <HeaderActionButton onClick={onScrapeAll}>{zhCN.library.scrape.all}</HeaderActionButton>}
        <IconButton
          size="sm"
          label={zhCN.library.manageRoots}
          aria-haspopup="menu"
          aria-expanded={manageExpanded}
          onClick={(event) => onManage(event.currentTarget)}
        >
          <Icon name="ellipsis" />
        </IconButton>
      </>}
    />
  );
}
