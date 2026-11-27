import { Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export interface BackUpButtonProps {
  onBack: () => void;
}

/** Floating "返回上一级" control (UI-R58-B3): one round glass button at the bottom-left of the main column. */
export function BackUpButton({ onBack }: BackUpButtonProps) {
  return (
    <button
      type="button"
      className="mp-files-back-btn mp-press"
      aria-label={zhCN.files.backToParent}
      title={zhCN.files.backToParent}
      onClick={onBack}
    >
      <Icon name="chevron-left" size={20} />
    </button>
  );
}
