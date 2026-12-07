import { useState } from "react";
import { Icon, IconButton } from "../../components";
import { zhCN } from "../../locales/zh-CN";
import { DriveMenu } from "./DriveMenu";

export function DriveToolbarMore({
  onCloudCreate,
  onCreate,
}: {
  onCloudCreate?: (origin: HTMLElement | null) => void;
  onCreate?: (origin: HTMLElement | null) => void;
}) {
  const [menu, setMenu] = useState<HTMLButtonElement | null>(null);
  const anchorBox = menu?.getBoundingClientRect();
  const close = (restore: boolean) => {
    if (restore) menu?.focus({ preventScroll: true });
    setMenu(null);
  };
  if (!onCloudCreate && !onCreate) return null;

  return <>
    <IconButton size="md" label={zhCN.files.more} className="mp-toolbar-more mp-press"
      aria-haspopup="menu" aria-expanded={Boolean(menu)} onClick={(event) => {
        if (menu) close(true);
        else setMenu(event.currentTarget);
      }}><Icon name="ellipsis" /></IconButton>
    {menu && anchorBox ? (
      <DriveMenu className="mp-more-popover"
        anchor={menu}
        label={zhCN.files.more}
        position={{ left: Math.max(8, anchorBox.right - 160), top: anchorBox.bottom + 7 }}
        transformOrigin="top right" onClose={close}>
        {onCloudCreate ? (
          <button type="button" role="menuitem" onClick={() => { close(true); onCloudCreate(menu); }}>
            <Icon name="download" size={16} />
            {zhCN.cloud.entry}
          </button>
        ) : null}
        {onCreate ? (
          <button type="button" role="menuitem" onClick={() => { close(true); onCreate(menu); }}>
            <Icon name="plus" size={16} />
            {zhCN.files.newFolder}
          </button>
        ) : null}
      </DriveMenu>
    ) : null}
  </>;
}
