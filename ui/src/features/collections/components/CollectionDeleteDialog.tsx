import { ConfirmDialog } from "../../../components/ConfirmDialog";
import type { CollectionDeletePreview } from "../../../domain/collections";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.collections;

export function CollectionDeleteDialog({ name, preview, onCancel, onConfirm }: { name: string; preview: CollectionDeletePreview; onCancel: () => void; onConfirm: () => void }) {
  return <ConfirmDialog open tier="destructive"
    title={t.deleteTitle(name)}
    body={t.deleteBody(preview.descendants, preview.distinctItems)}
    confirmLabel={t.deleteCollection}
    cancelLabel={t.cancel}
    onConfirm={onConfirm}
    onClose={onCancel}
  />;
}
