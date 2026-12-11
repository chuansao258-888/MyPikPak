import { zhCN } from "../../../locales/zh-CN";

const PILL_GLYPH = (
  <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
    strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M12 16V4" />
    <path d="M7 9l5-5 5 5" />
    <path d="M5 15v3a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-3" />
  </svg>
);

/**
 * TRF-DD04 / UPL-R2: the content column gets an accent ring (no glass over the files) and the
 * instruction sits in one capsule at the toast position, which the 已添加 toast replaces.
 */
export function DropOverlay({ folderName }: { folderName: string }) {
  return (
    <>
      <div className="mp-drop-ring" aria-hidden="true" />
      <div className="mp-drop-pill" role="status">
        <span className="mp-drop-pill-glyph" aria-hidden="true">{PILL_GLYPH}</span>
        <span>{zhCN.uploads.drop.title(folderName)}</span>
      </div>
    </>
  );
}
