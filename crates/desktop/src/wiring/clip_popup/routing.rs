use mypikpak_core::clipboard::{
    ClipboardDownloadLink, ClipboardLinkKind, MAX_POPUP_LINKS, clipboard_group_digest,
    parse_clipboard_download_links,
};
use mypikpak_core::cloud::CLOUD_CREATE_OPERATION;
use mypikpak_domain::cloud::CloudTaskKind;

use super::runtime::{ClipPopupItem, ClipPopupPayload, ClipboardPopupHost};
use crate::{
    platform::pickers::ResolvedCloudGrant,
    wiring::{AppState, ClipboardMagnetHit},
};

pub fn clipboard_now_ms() -> i64 {
    crate::wiring::wall_clock_now_ms()
}

pub(crate) fn kind_label(kind: ClipboardLinkKind) -> &'static str {
    match kind {
        ClipboardLinkKind::Magnet => "magnet",
        ClipboardLinkKind::Ed2k => "ed2k",
        ClipboardLinkKind::Thunder => "thunder",
        ClipboardLinkKind::Ftp => "ftp",
    }
}

impl AppState {
    /// CLD-POP-1/2 (R-CLD1): the single entry point the native clipboard
    /// listener calls on every `WM_CLIPBOARDUPDATE`. Preference off, no
    /// workspace, or no committed session performs zero clipboard reads.
    pub async fn on_clipboard_update(&self, now_ms: i64) {
        if !self
            .clipboard_magnet_enabled
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let Some(host) = self.clip_popup.host() else {
            return;
        };
        let Some(presence) = host.main_presence() else {
            return;
        };
        let projection = match self.session.restore_or_get_session().await {
            Ok(projection) => projection,
            Err(_) => return,
        };
        let Some(session) = projection.session else {
            return;
        };
        let Some(text) = self.read_clipboard_text() else {
            return;
        };
        let links = parse_clipboard_download_links(&text);
        if links.is_empty() {
            return;
        }
        let digest = clipboard_group_digest(&links);
        if !self.clip_popup.admit(&digest, now_ms) {
            return;
        }
        if presence.shows_in_app_dialog() {
            // F1: one link keeps the single in-page prompt; two or more (also
            // every >5 group) prefill the create dialog with all grants
            // through the summary 「在主窗口查看」 event instead of dropping
            // every link but the first.
            if links.len() == 1 {
                let Some(first) = links.into_iter().next() else {
                    return;
                };
                if let Some(hit) =
                    self.clipboard_link_hit("workspace", &session.session_id, Some(first))
                {
                    host.emit_link_hit(hit);
                }
            } else {
                let hits: Vec<ClipboardMagnetHit> = links
                    .into_iter()
                    .filter_map(|link| {
                        self.clipboard_link_hit("workspace", &session.session_id, Some(link))
                    })
                    .collect();
                if !hits.is_empty() {
                    host.emit_open_create(hits);
                }
            }
            return;
        }
        if links.len() > MAX_POPUP_LINKS {
            let label = "clip-popup-summary".to_owned();
            let payload = self.build_popup_payload(&label, &session.session_id, true, links);
            self.clip_popup.store_payload(&label, payload);
            // F2: the label is fixed, so a second >5 group while the summary
            // window is open replaces its payload and asks that window to
            // reload; it comes forward without a focus call. Only a missing
            // window is built.
            if host.popup_exists(&label) {
                host.notify_payload_updated(&label);
            } else if !host.open_popup(label.clone(), true) {
                self.clip_popup.remove_payload(&label);
            }
        } else {
            for link in links {
                let _ = self.open_link_popup(&*host, &session.session_id, link);
            }
        }
    }

    // reuse-ignore: locked popup section (check/take/open/requeue) over the single queue pop helper
    /// LNK-1 (MAG-1b amendment): a browser `magnet:` click opens the small
    /// popup instead of bringing the main window forward. Returns `true` when
    /// links remain queued and the caller must activate the main window and
    /// send `external_magnet_received` as before.
    pub async fn open_external_magnets(&self) -> bool {
        if !self.has_pending_external_magnet() {
            return false;
        }
        let projection = match self.session.restore_or_get_session().await {
            Ok(projection) => projection,
            Err(_) => return true,
        };
        let Some(session) = projection.session else {
            return true;
        };
        let Some(host) = self.clip_popup.host() else {
            return true;
        };
        let session_id = session.session_id;
        let _section = self.clip_popup.external_section();
        if host.workspace_window_exists() && self.require_capability(CLOUD_CREATE_OPERATION).is_ok()
        {
            while let Some(link) = self.pop_pending_external_magnet() {
                let download = ClipboardDownloadLink {
                    kind: ClipboardLinkKind::Magnet,
                    uri: link.uri.clone(),
                    fingerprint: link.fingerprint.clone(),
                    display_name: link.display_name.clone(),
                };
                if !self.open_link_popup(&*host, &session_id, download) {
                    self.requeue_pending_external_magnet(link);
                    break;
                }
            }
        }
        self.has_pending_external_magnet()
    }

    /// CLD-POP-2: at most `MAX_POPUP_LINKS` per-link windows stay open. A
    /// closed window frees its slot (`forget_clip_popup`); once the cap is
    /// reached the oldest still-open popup is closed before a new one opens.
    fn open_link_popup(
        &self,
        host: &dyn ClipboardPopupHost,
        session: &str,
        link: ClipboardDownloadLink,
    ) -> bool {
        while self.clip_popup.link_open_count() >= MAX_POPUP_LINKS {
            let Some(oldest) = self.clip_popup.evict_oldest_link() else {
                break;
            };
            host.close_popup(&oldest);
            self.clip_popup.remove_payload(&oldest);
        }
        let label = format!("clip-popup-{}", self.clip_popup.next_seq());
        let payload = self.build_popup_payload(&label, session, false, vec![link]);
        self.clip_popup.store_payload(&label, payload);
        if host.open_popup(label.clone(), false) {
            self.clip_popup.mark_link_open(&label);
            true
        } else {
            self.clip_popup.remove_payload(&label);
            false
        }
    }

    fn build_popup_payload(
        &self,
        label: &str,
        session: &str,
        summary: bool,
        links: Vec<ClipboardDownloadLink>,
    ) -> ClipPopupPayload {
        let items = links
            .into_iter()
            .map(|link| self.issue_popup_item(label, session, link))
            .collect();
        ClipPopupPayload {
            session_id: session.to_owned(),
            summary,
            items,
        }
    }

    fn issue_popup_item(
        &self,
        label: &str,
        session: &str,
        link: ClipboardDownloadLink,
    ) -> ClipPopupItem {
        let grant_id = match link.kind {
            ClipboardLinkKind::Magnet => self.cloud_grants.issue_magnet(label, session, link.uri),
            _ => self
                .cloud_grants
                .issue_link(label, session, CloudTaskKind::Url, link.uri),
        };
        ClipPopupItem {
            kind: link.kind,
            grant_id,
            fingerprint: link.fingerprint,
            display_name: link.display_name,
        }
    }

    /// `clip_popup_payload`: the popup's own hit data, read by its window label.
    pub fn clip_popup_payload(&self, label: &str) -> Option<ClipPopupPayload> {
        self.clip_popup.payload(label)
    }

    /// The popup window closed; forget the payload (grants expire on their own).
    pub fn forget_clip_popup(&self, label: &str) {
        self.clip_popup.remove_payload(label);
    }

    /// R-CLD2「在主窗口查看」: re-issue the summary's links as grants bound to
    /// the workspace window so its create dialog can prefill them.
    pub fn reissue_clip_popup_for_workspace(
        &self,
        label: &str,
        session: &str,
    ) -> Vec<ClipboardMagnetHit> {
        let Some(payload) = self.clip_popup.payload(label) else {
            return Vec::new();
        };
        payload
            .items
            .iter()
            .filter_map(|item| {
                let resolved = self
                    .cloud_grants
                    .resolve(&item.grant_id, label, session)
                    .ok()?;
                let grant_id = match resolved {
                    ResolvedCloudGrant::Magnet { text } => {
                        self.cloud_grants.issue_magnet("workspace", session, text)
                    }
                    ResolvedCloudGrant::Link { kind, text } => {
                        self.cloud_grants
                            .issue_link("workspace", session, kind, text)
                    }
                    ResolvedCloudGrant::Torrent { .. } => return None,
                };
                Some(ClipboardMagnetHit {
                    kind: kind_label(item.kind).into(),
                    grant_id,
                    fingerprint: item.fingerprint.clone(),
                    display_name: item.display_name.clone(),
                })
            })
            .collect()
    }

    /// Debug/test seam (mirrors `set_clipboard_share_source`): seed a popup
    /// payload for `label` from raw clipboard text so IPC tests can resolve a
    /// grant that is bound to a popup label without a native window.
    #[doc(hidden)]
    pub fn seed_clip_popup(&self, label: &str, session: &str, text: &str) -> usize {
        let links = parse_clipboard_download_links(text);
        if links.is_empty() {
            return 0;
        }
        let summary = links.len() > MAX_POPUP_LINKS;
        let payload = self.build_popup_payload(label, session, summary, links);
        let count = payload.items.len();
        self.clip_popup.store_payload(label, payload);
        count
    }

    #[doc(hidden)]
    pub fn set_clip_popup_host(&self, host: std::sync::Arc<dyn ClipboardPopupHost>) {
        self.clip_popup.set_host(host);
    }
}
