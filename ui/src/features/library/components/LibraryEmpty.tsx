import { Button, EmptyState, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

/** LIB-B01 / LIB-B23: empty wall with the primary import entry. */
export function LibraryEmpty({ onImport }: { onImport: () => void }) {
  const action = (
    <Button variant="primary" onClick={onImport}>
      <Icon name="plus" size={16} />
      {zhCN.library.importFromCloud}
    </Button>
  );
  return (
    <EmptyState
      icon="video"
      title={zhCN.library.emptyTitle}
      description={zhCN.library.emptyDescription}
      action={action}
    />
  );
}
