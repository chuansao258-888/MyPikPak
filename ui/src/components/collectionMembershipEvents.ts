export const COLLECTION_MEMBERSHIP_CHANGED_EVENT = "mypikpak:collection-membership-changed";

export function dispatchCollectionMembershipChanged(source?: string) {
  window.dispatchEvent(new CustomEvent(COLLECTION_MEMBERSHIP_CHANGED_EVENT, { detail: { source } }));
}
