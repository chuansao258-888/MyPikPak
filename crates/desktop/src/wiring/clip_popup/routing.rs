use mypikpak_core::clipboard::{
    ClipboardDownloadLink, ClipboardLinkKind, MAX_POPUP_LINKS, MainPresence, ShareLink,
    clipboard_group_digest, normalize_share_code, parse_clipboard_download_links, parse_share_link,
};
use mypikpak_core::cloud::CLOUD_CREATE_OPERATION;
use mypikpak_core::sync::lock;
use mypikpak_domain::{cloud::CloudTaskKind, error::DomainError};

use super::runtime::{
    ClipPopupItem, ClipPopupKind, ClipPopupPayload, ClipPopupSaveOrder, ClipPopupShare,
    ClipboardPopupHost, ShareGrantValue,
};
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

enum ClipboardHit {
    Links(Vec<ClipboardDownloadLink>),
    Share { link: ShareLink, code: String },
}

/// Finds what was copied from a single clipboard read. Download links take
/// precedence over share links, each gated by its own switch.
fn detect_clipboard_hit(text: &str, links_on: bool, shares_on: bool) -> Option<ClipboardHit> {
    if links_on {
        let links = parse_clipboard_download_links(text);
        if !links.is_empty() {
            return Some(ClipboardHit::Links(links));
        }
    }
    if shares_on
        && let Some(link) = parse_share_link(text)
        && let Some(code) = normalize_share_code(&link.url)
    {
        return Some(ClipboardHit::Share { link, code });
    }
    None
}

impl AppState {
    /// CLD-POP-1/2 (R-CLD1) & LC-115 R1/R2/R3: the single entry point the
    /// native clipboard listener calls on every `WM_CLIPBOARDUPDATE`. Both
    /// switches off, no workspace, no committed session, or the app's own
    /// write performs zero clipboard reads.
    pub async fn on_clipboard_update(&self, now_ms: i64) {
        let links_on = self
            .clipboard_magnet_enabled
            .load(std::sync::atomic::Ordering::Relaxed);
        let shares_on = self
            .clipboard_share_enabled
            .load(std::sync::atomic::Ordering::Relaxed);
        if !links_on && !shares_on {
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
        let sequence = self.clipboard_sequence_gate().flatten();
        if let Some(seq) = sequence
            && self.is_own_clipboard_sequence(seq)
        {
            return;
        }
        let Some(text) = self.read_clipboard_text() else {
            return;
        };
        if let Some(seq) = sequence {
            *lock(&self.clipboard_share_last_seq) = Some(seq);
        }
        let Some(hit) = detect_clipboard_hit(&text, links_on, shares_on) else {
            return;
        };
        self.route_clipboard_hit(&*host, presence, &session.session_id, hit, now_ms);
    }

    fn route_clipboard_hit(
        &self,
        host: &dyn ClipboardPopupHost,
        presence: MainPresence,
        session_id: &str,
        hit: ClipboardHit,
        now_ms: i64,
    ) {
        match hit {
            ClipboardHit::Links(links) => {
                let digest = clipboard_group_digest(&links);
                if !self.clip_popup.admit(&digest, now_ms) {
                    return;
                }
                self.route_links(host, presence, session_id, links);
            }
            ClipboardHit::Share { link, code } => {
                let digest = mypikpak_domain::ids::format_tag(b"clip-share", &[&code]);
                if !self.clip_popup.admit(&digest, now_ms) {
                    return;
                }
                self.route_share(host, presence, session_id, link, code);
            }
        }
    }

    // reuse-ignore: routing helper extracted from on_clipboard_update; calls ClipboardPopupHost methods
    fn route_links(
        &self,
        host: &dyn ClipboardPopupHost,
        presence: MainPresence,
        session_id: &str,
        links: Vec<ClipboardDownloadLink>,
    ) {
        if presence.shows_in_app_dialog() {
            // F1: one link keeps the single in-page prompt; two or more (also
            // every >5 group) prefill the create dialog with all grants
            // through the summary 「在主窗口查看」 event instead of dropping
            // every link but the first.
            if links.len() == 1 {
                let Some(first) = links.into_iter().next() else {
                    return;
                };
                if let Some(hit) = self.clipboard_link_hit("workspace", session_id, Some(first)) {
                    host.emit_link_hit(hit);
                }
            } else {
                let hits: Vec<ClipboardMagnetHit> = links
                    .into_iter()
                    .filter_map(|link| self.clipboard_link_hit("workspace", session_id, Some(link)))
                    .collect();
                if !hits.is_empty() {
                    host.emit_open_create(hits);
                }
            }
            return;
        }
        if links.len() > MAX_POPUP_LINKS {
            let label = "clip-popup-summary".to_owned();
            let payload = self.build_popup_payload(&label, session_id, true, links);
            self.clip_popup.store_payload(&label, payload);
            // F2: the label is fixed, so a second >5 group while the summary
            // window is open replaces its payload and asks that window to
            // reload; it comes forward without a focus call. Only a missing
            // window is built.
            if host.popup_exists(&label) {
                host.notify_payload_updated(&label);
            } else if !host.open_popup(label.clone(), ClipPopupKind::Summary) {
                self.clip_popup.remove_payload(&label);
            }
        } else {
            for link in links {
                let _ = self.open_link_popup(host, session_id, link);
            }
        }
    }

    // reuse-ignore: share routing helper extracted from on_clipboard_update; calls ClipboardPopupHost methods
    fn route_share(
        &self,
        host: &dyn ClipboardPopupHost,
        presence: MainPresence,
        session_id: &str,
        link: ShareLink,
        code: String,
    ) {
        if presence.shows_in_app_dialog() {
            let share = self.issue_clip_share("workspace", session_id, code, link.passcode);
            host.emit_share_hit(share);
            return;
        }
        self.open_popup_window(host, ClipPopupKind::Share, |label| {
            let share = self.issue_clip_share(label, session_id, code, link.passcode);
            ClipPopupPayload {
                session_id: session_id.to_owned(),
                summary: false,
                items: Vec::new(),
                share: Some(share),
            }
        });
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

    // reuse-ignore: shared popup cap/eviction/open helper called by both link and share routes
    /// CLD-POP-2: at most `MAX_POPUP_LINKS` per-link/share windows stay open. A
    /// closed window frees its slot (`forget_clip_popup`); once the cap is
    /// reached the oldest still-open popup is closed before a new one opens.
    fn open_popup_window(
        &self,
        host: &dyn ClipboardPopupHost,
        kind: ClipPopupKind,
        build: impl FnOnce(&str) -> ClipPopupPayload,
    ) -> bool {
        while self.clip_popup.link_open_count() >= MAX_POPUP_LINKS {
            let Some(oldest) = self.clip_popup.evict_oldest_link() else {
                break;
            };
            host.close_popup(&oldest);
            self.clip_popup.remove_payload(&oldest);
        }
        let label = format!("clip-popup-{}", self.clip_popup.next_seq());
        let payload = build(&label);
        self.clip_popup.store_payload(&label, payload);
        if host.open_popup(label.clone(), kind) {
            self.clip_popup.mark_link_open(&label);
            true
        } else {
            self.clip_popup.remove_payload(&label);
            false
        }
    }

    fn open_link_popup(
        &self,
        host: &dyn ClipboardPopupHost,
        session: &str,
        link: ClipboardDownloadLink,
    ) -> bool {
        self.open_popup_window(host, ClipPopupKind::Link, |label| {
            self.build_popup_payload(label, session, false, vec![link])
        })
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
            share: None,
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

    // reuse-ignore: AppState facade delegating to ClipShareGrants::issue_share with self.clock
    /// LC-115: issue a memory-only share grant bound to `label` and `session`.
    pub fn issue_clip_share(
        &self,
        label: &str,
        session: &str,
        share_code: String,
        passcode: Option<String>,
    ) -> ClipPopupShare {
        self.clip_popup.share_grants().issue_share(
            label,
            session,
            share_code,
            passcode,
            self.clock.now_ms(),
        )
    }

    /// LC-115: resolve a share grant owned by `label` and `session`.
    pub fn resolve_clip_share(
        &self,
        grant_id: &str,
        label: &str,
        session: &str,
    ) -> Result<ShareGrantValue, DomainError> {
        self.clip_popup
            .share_grants()
            .resolve_share(grant_id, label, session, self.clock.now_ms())
    }

    // reuse-ignore: AppState facade delegating to ClipShareGrants::remember_passcode with self.clock
    /// LC-115: store a verified passcode inside an existing share grant.
    pub fn remember_clip_share_passcode(
        &self,
        grant_id: &str,
        label: &str,
        session: &str,
        passcode: &str,
    ) {
        self.clip_popup.share_grants().remember_passcode(
            grant_id,
            label,
            session,
            passcode,
            self.clock.now_ms(),
        );
    }

    /// LC-115 R3: record the clipboard sequence number produced by this app's
    /// own write so both the listener and the focus readers skip it.
    #[doc(hidden)]
    pub fn record_own_clipboard_write(&self) {
        if let Some(sequence) = self.current_clipboard_sequence() {
            self.clip_popup.record_own_sequence(sequence);
            if !self.is_sequence_injected() {
                crate::platform::clipboard::record_own_sequence(sequence);
            }
        }
    }

    pub(in crate::wiring) fn is_own_clipboard_sequence(&self, sequence: u32) -> bool {
        if self.clip_popup.own_sequence() == Some(sequence) {
            return true;
        }
        !self.is_sequence_injected()
            && crate::platform::clipboard::last_own_sequence() == Some(sequence)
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

    /// LC-124 R6: re-issue a popup-bound share grant for the workspace window.
    pub fn reissue_clip_share_for_workspace(
        &self,
        label: &str,
        session: &str,
        grant_id: &str,
        passcode: Option<String>,
    ) -> Result<ClipPopupShare, DomainError> {
        let value = self.resolve_clip_share(grant_id, label, session)?;
        let effective_passcode = passcode.or(value.passcode);
        Ok(self.issue_clip_share("workspace", session, value.share_code, effective_passcode))
    }

    /// LC-124 R6: enqueue a popup save order for the workspace to take in FIFO order.
    pub fn push_clip_popup_save_order(&self, order: ClipPopupSaveOrder) -> Result<(), DomainError> {
        self.clip_popup.push_save_order(order)
    }

    /// LC-124 R6: drain pending popup save orders for `session_id` in FIFO order.
    pub fn take_clip_popup_save_orders(&self, session_id: &str) -> Vec<ClipPopupSaveOrder> {
        self.clip_popup.take_save_orders(session_id)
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
    pub fn seed_clip_share_popup(
        &self,
        label: &str,
        session: &str,
        share_code: String,
        passcode: Option<String>,
    ) -> ClipPopupShare {
        let share = self.issue_clip_share(label, session, share_code, passcode);
        self.clip_popup.store_payload(
            label,
            ClipPopupPayload {
                session_id: session.to_owned(),
                summary: false,
                items: Vec::new(),
                share: Some(share.clone()),
            },
        );
        share
    }

    #[doc(hidden)]
    pub fn set_clip_popup_host(&self, host: std::sync::Arc<dyn ClipboardPopupHost>) {
        self.clip_popup.set_host(host);
    }
}
