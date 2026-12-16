import { Icon, IconButton } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export interface BackUpButtonProps {
  onBack: () => void;
  label?: string;
}

/** R59-C "返回上一级": a 32x32 round glass button at the start of the Files title row, left of the folder title. */
export function BackUpButton({ onBack, label = zhCN.files.backToParent }: BackUpButtonProps) {
  return (
    <IconButton size="md" appearance="glass" label={label}
      className="mp-files-back-btn mp-press"
      onClick={onBack}
    >
      <Icon name="chevron-left" size={18} />
    </IconButton>
  );
}
