import { ConfirmDialog } from "../../../components/ConfirmDialog";
import type { CollectionDeletePreview } from "../../../domain/collections";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

export function CollectionDeleteDialog({ hostedInLibrary = false, name, preview, onCancel, onConfirm }: { hostedInLibrary?: boolean; name: string; preview: CollectionDeletePreview; onCancel: () => void; onConfirm: () => void }) {
  const t = collectionsCopy(hostedInLibrary);
  return <ConfirmDialog open tier="destructive"
    title={t.deleteTitle(name)}
    body={t.deleteBody(preview.descendants, preview.distinctItems)}
    confirmLabel={t.deleteCollection}
    cancelLabel={t.cancel}
    onConfirm={onConfirm}
    onClose={onCancel}
  />;
}
