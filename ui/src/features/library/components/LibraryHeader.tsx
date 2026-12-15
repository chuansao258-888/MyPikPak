import { Button, Icon, IconButton, PageHeader, useCompactViewport } from "../../../components";
import { LibrarySegments } from "./LibrarySegments";
import type { LibrarySegment } from "../hooks/useLibraryPrefs";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  selection?: React.ReactNode;
  onScrapeAll?: () => void;
  /** LIB2-3: the header progress entry (scrape running / failed writes). */
  progress?: React.ReactNode;
  /** H0-L11: the current segment's own count; absent on 片单 and entity pages. */
  meta?: string;
  segment: LibrarySegment;
  onSegment: (segment: LibrarySegment) => void;
  onManage: (anchor: HTMLButtonElement) => void;
  manageExpanded: boolean;
}

/** LIB-B28: shared PageHeader row — title, count, selection summary, segments
 *  (controls) and the scrape/progress/manage tools. LIB2-6: 导入… is no longer a
 *  header pill; it lives in the shell toolbar (see LibraryImportAction) or, in a
 *  compact window, in this menu. 刮削全部未刮削 uses the same secondary weight and
 *  collapses to an icon below 1120 px (H0-L03, CONS-R9). */
export function LibraryHeader({ selection, onScrapeAll, progress, meta, segment, onSegment, onManage, manageExpanded }: Props) {
  const compact = useCompactViewport();
  return (
    <PageHeader
      title={zhCN.library.title}
      meta={meta}
      rightSlot={selection}
      controls={<LibrarySegments value={segment} onChange={onSegment} />}
      tools={<>
        {progress}
        {onScrapeAll && (compact
          ? <IconButton size="sm" label={zhCN.library.scrape.all} onClick={onScrapeAll}>
            <Icon name="sparkle" size={16} />
          </IconButton>
          : <Button variant="secondary" size="sm" onClick={onScrapeAll}>{zhCN.library.scrape.all}</Button>)}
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
