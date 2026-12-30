import { useState } from "react";
import { Checkbox } from "../../../components";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { zhCN } from "../../../locales/zh-CN";

const text = zhCN.library.scrape;

export interface ScrapeOptionsChoice {
  overwrite: boolean;
  withSubtitles: boolean;
  auto: boolean;
}

export interface ScrapeOptionsDialogProps {
  count: number;
  defaultSubtitles: boolean;
  defaultAuto: boolean;
  onConfirm: (choice: ScrapeOptionsChoice) => void;
  onClose: () => void;
}

/** LC-146 R1: asks for batch scrape options before starting a look-up of two or more works. */
// reuse-ignore: asks for batch scrape options using ConfirmDialog with three checkboxes, not an item list.
export function ScrapeOptionsDialog({ count, defaultSubtitles, defaultAuto, onConfirm, onClose }: ScrapeOptionsDialogProps) {
  const [overwrite, setOverwrite] = useState(false);
  const [withSubtitles, setWithSubtitles] = useState(defaultSubtitles);
  const [auto, setAuto] = useState(defaultAuto);

  return (
    <ConfirmDialog
      tier="light"
      title={text.optionsTitle(count)}
      cancelLabel={text.cancel}
      confirmLabel={text.optionsConfirm}
      onClose={onClose}
      onConfirm={() => onConfirm({ overwrite, withSubtitles, auto })}
    >
      <div className="mp-scrape-options-dialog">
        <Checkbox
          label={text.optionsOverwrite}
          hint={text.optionsOverwriteHint}
          checked={overwrite}
          onChange={setOverwrite}
        />
        <Checkbox
          label={text.withSubtitles}
          checked={withSubtitles}
          onChange={setWithSubtitles}
        />
        <Checkbox
          label={text.optionsAuto}
          hint={text.optionsAutoHint}
          checked={auto}
          onChange={setAuto}
        />
      </div>
    </ConfirmDialog>
  );
}
