import { SegmentedControl } from "../../../components/SegmentedControl";
import type { LibrarySegment } from "../hooks/useLibraryPrefs";
import { zhCN } from "../../../locales/zh-CN";

export function LibrarySegments({ value, onChange }: { value: LibrarySegment; onChange: (value: LibrarySegment) => void }) {
  const s = zhCN.library.segments;
  return <SegmentedControl ariaLabel={zhCN.library.segmentsAria} value={value} onChange={onChange} options={[
    { value: "works", label: s.works },
    { value: "actors", label: s.actors },
    { value: "series", label: s.series },
    { value: "studios", label: s.studios },
    { value: "tags", label: s.tags },
    { value: "collections", label: s.collections },
  ]} />;
}
