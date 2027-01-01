import type { RefObject } from "react";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { InlineNotice } from "../../../components/InlineNotice";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { DEFAULT_TARGET_LANGUAGE, targetLanguageName } from "./languages";
import { lacksModel } from "./state";
import type { SubtitleAiPart, SubtitleAiParts } from "./types";
import type { SubtitleAiController } from "./useSubtitleAi";

const copy = zhCN.player.subtitleAi;

function size(bytes: number): string {
  return formatByteSize(bytes, "file", "", { compact: true });
}

function describePart(part: SubtitleAiPart, nvidia: boolean, targetLang: string): string {
  if (part.id === "listen") return copy.listenDesc;
  if (part.id === "engine") return nvidia ? copy.engineNvidia : copy.engineOther;
  return copy.translateDesc(targetLang === DEFAULT_TARGET_LANGUAGE ? copy.chinese : targetLanguageName(targetLang));
}

export interface SubtitleAiDownloadDialogProps {
  ai: SubtitleAiController;
  parts: SubtitleAiParts;
  originRef: RefObject<HTMLButtonElement | null>;
  /** 「下载」: the owner closes the dialog and shows the download in the panel, in the same frame. */
  onDownload: () => void;
}

/** SAI-R2: nothing is downloaded without this dialog. PlayerPage holds it, so it outlives the panel. */
// reuse-ignore: this confirmation composes InlineNotice with the model list and download choices.
export function SubtitleAiDownloadDialog({ ai, parts, originRef, onDownload }: SubtitleAiDownloadDialogProps) {
  if (!ai.dialog) return null;
  const { folder, failure, request } = ai.dialog;
  const lacking = parts.missingBytes - (folder?.freeBytes ?? parts.freeBytes);
  const missing = size(parts.missingBytes);
  return (
    <ConfirmDialog
      layout="panel"
      title={copy.dialogTitle}
      body={parts.items.some((part) => part.present) ? copy.dialogBodyPartly : copy.dialogBody}
      cancelLabel={copy.cancel}
      middleAction={lacksModel(parts) ? { label: copy.pickFile, onSelect: ai.pickFile } : undefined}
      confirmLabel={lacking > 0 ? copy.otherFolder : copy.download(missing)}
      originElement={originRef.current}
      onConfirm={lacking > 0 ? ai.pickFolder : onDownload}
      onClose={ai.closeDialog}
    >
      <div className="mp-player-ai-dialog">
        <ul className="mp-player-ai-parts">
          {parts.items.map((part) => (
            <li key={part.id} className="mp-player-ai-part">
              <div>
                <span className="mp-player-ai-part-name">{copy.parts[part.id]}</span>
                <span className="mp-player-ai-part-desc">{describePart(part, parts.nvidia, request.targetLang)}</span>
              </div>
              <span className="mp-player-ai-part-desc">
                {part.custom ? copy.partCustom : part.present ? copy.partPresent : size(part.bytes)}
              </span>
            </li>
          ))}
        </ul>
        <p className="mp-player-ai-note">{copy.dialogNote(missing, folder?.folder ?? parts.folder)}</p>
        {lacking > 0 ? (
          <InlineNotice className="mp-player-ai-notice" tone="warning" size="sm" fullWidth message={copy.notEnoughSpace(size(lacking))} />
        ) : null}
        {failure ? (
          <InlineNotice className="mp-player-ai-notice" tone="error" size="sm" fullWidth
            message={failure === "file" ? copy.pickFileFailed : copy.pickFolderFailed} />
        ) : null}
      </div>
    </ConfirmDialog>
  );
}
