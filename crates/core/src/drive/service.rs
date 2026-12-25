use std::sync::{Arc, Mutex};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveFacet, DriveListQuery, EntryId, FilterCategory, FolderCreateOutcome,
        RenameOutcome,
    },
    error::DomainError,
};

use crate::{
    capability::CapabilityService, session::SessionService, shared::cursor_chain::CursorChains,
};

use super::{DriveRemote, MoveHints, ledger, write, write::ReconcileOutcome};

pub struct DriveService {
    pub(super) foreground_gate: Arc<super::ForegroundActivityGate>,
    pub(super) capability: Arc<CapabilityService>,
    pub(super) session: Arc<SessionService>,
    pub(super) remote: Option<Arc<dyn DriveRemote>>,
    pub(super) cursors: Mutex<CursorChains<(DriveListQuery, bool)>>,
    pub(super) facet_cursors: Mutex<CursorChains<FacetChainKey>>,
    pub(super) ledger: Mutex<ledger::WriteLedger>,
    pub(super) write_gate: tokio::sync::Mutex<()>,
}

/// Facet cursor chains bind `sessionId + facet + filter + sort` independently
/// from directory chains (M7-D02).
#[derive(Clone, PartialEq, Eq)]
pub(super) struct FacetChainKey {
    pub(super) facet: DriveFacet,
    pub(super) filter_category: FilterCategory,
    pub(super) sort_field: mypikpak_domain::drive::SortField,
    pub(super) sort_direction: mypikpak_domain::drive::SortDirection,
}

impl DriveService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn DriveRemote>>,
    ) -> Self {
        Self {
            foreground_gate: Arc::new(super::ForegroundActivityGate::default()),
            capability,
            session,
            remote,
            cursors: Mutex::default(),
            facet_cursors: Mutex::default(),
            ledger: Mutex::default(),
            write_gate: tokio::sync::Mutex::default(),
        }
    }

    pub fn with_foreground_gate(mut self, gate: Arc<super::ForegroundActivityGate>) -> Self {
        self.foreground_gate = gate;
        self
    }

    pub(super) fn raw_remote(&self, operation: &str) -> Result<&dyn DriveRemote, DomainError> {
        self.capability.require_enabled(operation)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
    }

    pub(super) fn remote(&self, operation: &str) -> Result<&dyn DriveRemote, DomainError> {
        self.raw_remote(operation)
    }
}

impl DriveService {
    pub async fn create_folder(
        &self,
        expected_session_id: &str,
        request_id: &str,
        parent_id: Option<EntryId>,
        name: String,
    ) -> Result<FolderCreateOutcome, DomainError> {
        write::create_folder(self, expected_session_id, request_id, parent_id, name).await
    }

    pub async fn rename_entry(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_id: EntryId,
        new_name: String,
    ) -> Result<RenameOutcome, DomainError> {
        write::rename_entry(self, expected_session_id, request_id, entry_id, new_name).await
    }

    pub async fn set_starred(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        starred: bool,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        write::set_starred(self, expected_session_id, request_id, entry_ids, starred).await
    }

    pub async fn move_entries(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        write::move_entries(
            self,
            expected_session_id,
            request_id,
            entry_ids,
            target,
            None,
        )
        .await
    }

    /// LIB-B44: a batch move with the light heads already read by the
    /// organizer, so the entries and the target are not read again.
    // reuse-ignore: hinted move variant; move_entries is the public move without hints
    pub async fn move_entries_with_hints(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
        hints: MoveHints,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        write::move_entries(
            self,
            expected_session_id,
            request_id,
            entry_ids,
            target,
            Some(hints),
        )
        .await
    }

    pub async fn copy_entries(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        write::copy_entries(self, expected_session_id, request_id, entry_ids, target).await
    }

    pub async fn reconcile_mutation(
        &self,
        expected_session_id: &str,
        receipt: &mypikpak_domain::drive::MutationReceiptId,
    ) -> Result<ReconcileOutcome, DomainError> {
        write::reconcile(self, expected_session_id, receipt).await
    }

    pub async fn pending_receipt(
        &self,
        expected_session_id: &str,
        request_id: &str,
    ) -> Result<mypikpak_domain::drive::MutationReceiptId, DomainError> {
        write::pending_receipt(self, expected_session_id, request_id).await
    }
}
