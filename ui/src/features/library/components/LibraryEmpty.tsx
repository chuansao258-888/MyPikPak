import { Button, EmptyState, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
export function LibraryEmpty({ onImport }: { onImport: () => void }) {
  return <EmptyState icon="video" title={zhCN.library.emptyTitle} description={zhCN.library.emptyDescription} action={<Button variant="primary" onClick={onImport}><Icon name="plus" size={16} />{zhCN.library.importFromCloud}</Button>} />;
}
