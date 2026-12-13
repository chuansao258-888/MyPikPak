import { SegmentedControl } from "../../../components/SegmentedControl";
import type { LibrarySegment } from "../hooks/useLibraryPrefs";
export function LibrarySegments({ value, onChange }: { value: LibrarySegment; onChange: (value: LibrarySegment) => void }) {
  return <SegmentedControl ariaLabel="影库分段" value={value} onChange={onChange} options={[
    { value: "works", label: "作品" },
    { value: "actors", label: "演员" },
    { value: "series", label: "系列" },
    { value: "studios", label: "厂商" },
    { value: "tags", label: "标签" },
    { value: "collections", label: "片单" },
  ]} />;
}
