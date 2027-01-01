//! One request and its answer. CLI-R12: after a lost connection a write goes
//! again only to the same instance of the app, else nobody knows its outcome.

use mypikpak_domain::control::{
    AppFrame, ControlError, ControlErrorCode, ControlEvent, ControlReply, ControlRequest,
    ControlRow, ControlWait, ControlWrite,
};

use crate::connect::{self, Broken, Deadline, Host, Session};

pub(crate) struct Answer {
    pub(crate) app_version: String,
    pub(crate) reply: ControlReply,
    pub(crate) rows: Vec<ControlRow>,
}

/// The write part of a request that changes something.
// reuse-ignore: accesses the existing request write metadata
pub(crate) fn write_of(request: &ControlRequest) -> Option<&ControlWrite> {
    use ControlRequest::*;
    match request {
        AppStatus
        | Quota
        | Ls { .. }
        | Info { .. }
        | Search { .. }
        | Find { .. }
        | TrashList { .. }
        | TransfersList { .. }
        | TasksList { .. }
        | Duplicates { .. }
        | ArchiveList { .. }
        | ArchiveStatus { .. }
        | HistoryList { .. }
        | LibraryRoots
        | LibraryWorks { .. }
        | LibraryInfo { .. }
        | LibraryNames { .. }
        | ScrapeResults { .. }
        | OrganizeStatus
        | CollectionsList
        | CollectionItems { .. }
        | SharesList { .. }
        | ShareInfo { .. }
        | ShareView { .. } => None,
        Mkdir { write, .. }
        | Mv { write, .. }
        | Cp { write, .. }
        | Rename { write, .. }
        | RenameMany { write, .. }
        | Rm { write, .. }
        | TrashRestore { write, .. }
        | Upload { write, .. }
        | Download { write, .. }
        | TransfersPause { write, .. }
        | TransfersResume { write, .. }
        | TransfersCancel { write, .. }
        | Add { write, .. }
        | Subtitle { write, .. }
        | Star { write, .. }
        | Unpack { write, .. }
        | LibraryRootAdd { write, .. }
        | LibraryRootRemove { write, .. }
        | LibraryTag { write, .. }
        | LibraryTagRename { write, .. }
        | LibraryCode { write, .. }
        | LibrarySync { write, .. }
        | ScrapePreview { write, .. }
        | ScrapeChoose { write, .. }
        | ScrapeApply { write, .. }
        | OrganizePlan { write, .. }
        | OrganizeRun { write, .. }
        | OrganizeStop { write, .. }
        | OrganizeResume { write, .. }
        | OrganizeUndo { write, .. }
        | CollectionCreate { write, .. }
        | CollectionRename { write, .. }
        | CollectionMove { write, .. }
        | CollectionAdd { write, .. }
        | CollectionRemove { write, .. }
        | ShareCreate { write, .. }
        | ShareSave { write, .. } => Some(write),
    }
}

// reuse-ignore: mutably accesses the existing request write metadata
pub(crate) fn write_of_mut(request: &mut ControlRequest) -> Option<&mut ControlWrite> {
    use ControlRequest::*;
    match request {
        AppStatus
        | Quota
        | Ls { .. }
        | Info { .. }
        | Search { .. }
        | Find { .. }
        | TrashList { .. }
        | TransfersList { .. }
        | TasksList { .. }
        | Duplicates { .. }
        | ArchiveList { .. }
        | ArchiveStatus { .. }
        | HistoryList { .. }
        | LibraryRoots
        | LibraryWorks { .. }
        | LibraryInfo { .. }
        | LibraryNames { .. }
        | ScrapeResults { .. }
        | OrganizeStatus
        | CollectionsList
        | CollectionItems { .. }
        | SharesList { .. }
        | ShareInfo { .. }
        | ShareView { .. } => None,
        Mkdir { write, .. }
        | Mv { write, .. }
        | Cp { write, .. }
        | Rename { write, .. }
        | RenameMany { write, .. }
        | Rm { write, .. }
        | TrashRestore { write, .. }
        | Upload { write, .. }
        | Download { write, .. }
        | TransfersPause { write, .. }
        | TransfersResume { write, .. }
        | TransfersCancel { write, .. }
        | Add { write, .. }
        | Subtitle { write, .. }
        | Star { write, .. }
        | Unpack { write, .. }
        | LibraryRootAdd { write, .. }
        | LibraryRootRemove { write, .. }
        | LibraryTag { write, .. }
        | LibraryTagRename { write, .. }
        | LibraryCode { write, .. }
        | LibrarySync { write, .. }
        | ScrapePreview { write, .. }
        | ScrapeChoose { write, .. }
        | ScrapeApply { write, .. }
        | OrganizePlan { write, .. }
        | OrganizeRun { write, .. }
        | OrganizeStop { write, .. }
        | OrganizeResume { write, .. }
        | OrganizeUndo { write, .. }
        | CollectionCreate { write, .. }
        | CollectionRename { write, .. }
        | CollectionMove { write, .. }
        | CollectionAdd { write, .. }
        | CollectionRemove { write, .. }
        | ShareCreate { write, .. }
        | ShareSave { write, .. } => Some(write),
    }
}

/// Whether the reply comes only when the work has ended.
fn waits(request: &ControlRequest) -> bool {
    use ControlRequest::*;
    matches!(
        request,
        Upload { wait, .. }
        | Download { wait, .. }
        | Add { wait, .. }
        | Subtitle { wait, .. }
        | Unpack { wait, .. }
        | ScrapePreview { wait, .. }
        | ScrapeApply { wait, .. }
        | OrganizeRun { wait, .. }
        | OrganizeUndo { wait, .. } if *wait != ControlWait::Queued
    )
}

/// Where to see what a command did.
// reuse-ignore: user hint naming a follow-up CLI command; desktop command_op returns the log op name
fn look_at(request: &ControlRequest) -> &'static str {
    use ControlRequest::*;
    match request {
        Upload { .. }
        | Download { .. }
        | TransfersPause { .. }
        | TransfersResume { .. }
        | TransfersCancel { .. } => "Look with: mypikpak transfers list",
        Add { .. } => "Look with: mypikpak tasks list",
        Rm { .. } | TrashRestore { .. } => "Look with: mypikpak trash list",
        LibraryRootAdd { .. }
        | LibraryRootRemove { .. }
        | LibraryTag { .. }
        | LibraryTagRename { .. }
        | LibraryCode { .. }
        | LibrarySync { .. }
        | ScrapePreview { .. }
        | ScrapeChoose { .. }
        | ScrapeApply { .. } => "Look with: mypikpak library works",
        OrganizePlan { .. }
        | OrganizeRun { .. }
        | OrganizeStop { .. }
        | OrganizeResume { .. }
        | OrganizeUndo { .. } => "Look with: mypikpak library organize-status",
        CollectionCreate { .. }
        | CollectionRename { .. }
        | CollectionMove { .. }
        | CollectionAdd { .. }
        | CollectionRemove { .. } => "Look with: mypikpak collections list",
        ShareCreate { .. } | ShareSave { .. } => "Look with: mypikpak shares list",
        Unpack { .. } => "Look with: mypikpak ls",
        _ => "Look with: mypikpak ls",
    }
}

/// Whether the command may have changed something without a reply.
fn changes(request: &ControlRequest) -> Option<&ControlWrite> {
    write_of(request).filter(|write| !write.dry_run)
}

fn outcome_unknown(request: &ControlRequest, write: &ControlWrite) -> ControlError {
    let mut error = ControlError::new(
        ControlErrorCode::OutcomeUnknown,
        "The connection ended; nobody knows whether the command took effect.",
        look_at(request),
    );
    error.details = vec![write.request_id.clone()];
    error
}

// reuse-ignore: maps broken client pipe transport to a ControlError; desktop fixed_message holds server messages
fn failure(request: &ControlRequest, broken: Broken) -> ControlError {
    if broken == Broken::TimedOut && waits(request) {
        return ControlError::new(
            ControlErrorCode::WaitTimeout,
            "The time ran out; the work goes on.",
            look_at(request),
        );
    }
    if let Some(write) = changes(request) {
        return outcome_unknown(request, write);
    }
    let message = match broken {
        Broken::Lost => "The connection to MyPikPak ended.",
        Broken::TimedOut => "No answer within the time.",
        Broken::Garbled => "The app sent something this program does not understand.",
    };
    ControlError::new(ControlErrorCode::AppUnreachable, message, "Try again.")
}

/// The answer after `--follow` shows each row as it ended, not as it began.
fn keep_last(rows: &mut [ControlRow], changed: ControlRow) {
    let is_same = |row: &ControlRow| match (row, &changed) {
        (ControlRow::Item(old), ControlRow::Item(new)) => old.item == new.item,
        (ControlRow::Transfer(old), ControlRow::Transfer(new)) => old.id == new.id,
        (ControlRow::Task(old), ControlRow::Task(new)) => old.id == new.id,
        _ => false,
    };
    if let Some(at) = rows.iter().position(is_same) {
        rows[at] = changed;
    }
}

/// `None`: nobody reads the changes any more.
fn talk(
    session: &mut Session,
    request: &ControlRequest,
    deadline: &Deadline,
    on_change: &mut dyn FnMut(&ControlRow) -> bool,
) -> Result<Option<Answer>, Broken> {
    session.send(request, deadline)?;
    let mut rows = Vec::new();
    loop {
        match session.next(deadline)? {
            AppFrame::Event(ControlEvent::Rows(more)) => rows.extend(more),
            AppFrame::Event(ControlEvent::Changed(row)) => {
                if !on_change(&row) {
                    return Ok(None);
                }
                keep_last(&mut rows, *row);
            }
            AppFrame::Reply(reply) => {
                return Ok(Some(Answer {
                    app_version: session.hello.app_version.clone(),
                    reply,
                    rows,
                }));
            }
            AppFrame::Hello(_) => return Err(Broken::Garbled),
        }
    }
}

pub(crate) fn exchange(
    host: &dyn Host,
    request: &ControlRequest,
    launch: bool,
    deadline: &Deadline,
    on_change: &mut dyn FnMut(&ControlRow) -> bool,
) -> Result<Option<Answer>, ControlError> {
    let mut session = connect::connect(host, launch, deadline)?;
    match talk(&mut session, request, deadline, on_change) {
        Ok(answer) => return Ok(answer),
        Err(Broken::Lost) => {}
        Err(broken) => return Err(failure(request, broken)),
    }
    let instance = session.hello.instance.clone();
    drop(session);
    let write = changes(request);
    // A new instance could not answer a write, so none is started for one.
    let mut again = match (
        connect::connect(host, launch && write.is_none(), deadline),
        write,
    ) {
        (Ok(again), None) => again,
        (Ok(again), Some(_)) if again.hello.instance == instance => again,
        (Err(error), None) => return Err(error),
        (_, Some(write)) => return Err(outcome_unknown(request, write)),
    };
    talk(&mut again, request, deadline, on_change).map_err(|broken| failure(request, broken))
}
