/** Common labels every drive FolderPickerDialog shares; each caller supplies its own title/confirm
 *  and may name the root and cancel texts of its own feature. */
export interface FolderPickerLabelSource {
  rootAncestor: string;
  pickerBackLabel: string;
  pickerCurrentLocationLabel: (name: string) => string;
  pickerLoadingLabel: string;
  pickerEmptyLabel: string;
  pickerEmptyHint: string;
  pickerRetryLabel: string;
  pickerReloadLabel: string;
  cancelLabel: string;
}

export interface FolderPickerLabelSet {
  title: string;
  rootLabel: string;
  backLabel: string;
  currentLocationLabel: (name: string) => string;
  loadingLabel: string;
  emptyLabel: string;
  emptyHint: string;
  retryLabel: string;
  reloadLabel: string;
  confirmLabel: string;
  cancelLabel: string;
}

export function folderPickerLabels(
  source: FolderPickerLabelSource,
  options: { title: string; confirmLabel: string; rootLabel?: string; cancelLabel?: string },
): FolderPickerLabelSet {
  return {
    title: options.title,
    rootLabel: options.rootLabel ?? source.rootAncestor,
    backLabel: source.pickerBackLabel,
    currentLocationLabel: source.pickerCurrentLocationLabel,
    loadingLabel: source.pickerLoadingLabel,
    emptyLabel: source.pickerEmptyLabel,
    emptyHint: source.pickerEmptyHint,
    retryLabel: source.pickerRetryLabel,
    reloadLabel: source.pickerReloadLabel,
    confirmLabel: options.confirmLabel,
    cancelLabel: options.cancelLabel ?? source.cancelLabel,
  };
}
