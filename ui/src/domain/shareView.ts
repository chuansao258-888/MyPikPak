export const OPEN_EXTERNAL_SHARE_EVENT = "mypikpak:open-external-share";

/** SHR-UI-R2: hands the share URL to the shell so the existing ExternalSharePage resolve flow opens. */
export function openShareExternally(shareUrl: string): void {
  window.dispatchEvent(new CustomEvent(OPEN_EXTERNAL_SHARE_EVENT, { detail: { shareUrl } }));
}
