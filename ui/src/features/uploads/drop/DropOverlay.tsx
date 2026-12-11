import { zhCN } from "../../../locales/zh-CN";

const UPLOAD_GLYPH = (
  <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8"
    strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M12 16V4" />
    <path d="M7 9l5-5 5 5" />
    <path d="M5 15v3a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-3" />
  </svg>
);

/** TRF-DD04: glass drop card over the file area (UPL-R1 demo markup, tokens only). */
export function DropOverlay({ folderName }: { folderName: string }) {
  return (
    <div className="mp-drop-overlay" role="presentation">
      <div className="mp-drop-card">
        <span className="mp-drop-glyph" aria-hidden="true">{UPLOAD_GLYPH}</span>
        <p className="mp-drop-title">{zhCN.uploads.drop.title(folderName)}</p>
        <p className="mp-drop-hint">{zhCN.uploads.drop.hint}</p>
      </div>
    </div>
  );
}
