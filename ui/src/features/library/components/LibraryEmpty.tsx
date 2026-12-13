import { Button, EmptyState, Icon } from "../../../components";
export function LibraryEmpty({ onImport }: { onImport: () => void }) {
  return <EmptyState icon="video" title="影库还是空的" description="选择存放作品的云盘文件夹，影库会自动识别里面的作品" action={<Button variant="primary" onClick={onImport}><Icon name="plus" size={16} />从云盘导入…</Button>} />;
}
