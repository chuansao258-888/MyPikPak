import { zhCN } from "../../../locales/zh-CN";

/** LIB2-5: subtitle = a file ending .srt/.ass/.ssa/.vtt (case-insensitive). */
const SUBTITLE_EXTENSIONS = [".srt", ".ass", ".ssa", ".vtt"];

export function isSubtitleFile(name: string): boolean {
  const lower = name.toLowerCase();
  return SUBTITLE_EXTENSIONS.some((extension) => lower.endsWith(extension));
}

/** Small 「字幕」 marker; colours, radius and type come from tokens.css. */
export function SubtitleBadge() {
  return <span className="mp-subtitle-badge" aria-label={zhCN.library.metadata.subtitleBadgeAria}>{zhCN.library.metadata.subtitleBadge}</span>;
}
