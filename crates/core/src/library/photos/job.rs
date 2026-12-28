//! APH-R4/R7: one photo run, from the actors without a photo to its last event.

use super::{
    ActorPhotoChange, ActorPhotoProgress, ActorPhotoRunState,
    lookup::{Answer, Lookup},
    progress::{Emitter, Recorded},
};
use crate::library::{
    CodeKind, classify, fold_facet_query,
    ports::{LibraryStore, MissingPhotoActor, PhotoSources, PhotoWorkCode},
};
use crate::session::SessionService;
use mypikpak_domain::error::DomainError;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tokio::sync::{mpsc::UnboundedSender, watch};

pub(crate) struct PhotoRun {
    pub session_id: String,
    pub epoch: u64,
    pub account: String,
    pub job_id: String,
    pub total: u64,
    pub cancel: watch::Receiver<bool>,
    pub sources: Arc<dyn PhotoSources>,
    pub store: Arc<dyn LibraryStore>,
    pub session: Arc<SessionService>,
    pub events: UnboundedSender<ActorPhotoProgress>,
}

/// The user stopped the run, or its account is no longer the current one.
pub(super) fn stopped(run: &PhotoRun) -> bool {
    *run.cancel.borrow()
        || run
            .session
            .with_committed_account(&run.session_id, Some(run.epoch), |_, _| Ok(()))
            .is_err()
}

fn end_state(error: DomainError) -> ActorPhotoRunState {
    match error {
        DomainError::SessionChanged => ActorPhotoRunState::Stopped,
        _ => ActorPhotoRunState::Failed,
    }
}

async fn write(
    run: &PhotoRun,
    job: impl FnOnce(&dyn LibraryStore, &str) -> Result<(), DomainError> + Send + 'static,
) -> Result<(), ActorPhotoRunState> {
    let store = Arc::clone(&run.store);
    run.session
        .with_committed_write(&run.session_id, Some(run.epoch), move |account| {
            job(store.as_ref(), account)
        })
        .await
        .map_err(end_state)
}

/// Stores the photo of one actor, or `none` when every source was asked and
/// none has one.
async fn save(
    run: &PhotoRun,
    actor: &MissingPhotoActor,
    checked_at: i64,
    photo: Option<Vec<u8>>,
) -> Result<(), ActorPhotoRunState> {
    let folded = fold_facet_query(&actor.name);
    let work_count = actor.work_count;
    write(run, move |store, account| {
        let state = if photo.is_some() { "ok" } else { "none" };
        store.save_actor_photo(
            account,
            &folded,
            state,
            checked_at,
            work_count,
            photo.as_deref(),
        )
    })
    .await
}

// reuse-ignore: actor photo run loop (APH-R4/R7); unrelated to the subtitle worker run
pub(crate) async fn run(run: PhotoRun) -> ActorPhotoRunState {
    let mut emitter = Emitter::new(&run);
    let state = match walk(&run, &mut emitter).await {
        Err(ActorPhotoRunState::Failed) => ActorPhotoRunState::Failed,
        _ if stopped(&run) => ActorPhotoRunState::Stopped,
        Ok(()) => ActorPhotoRunState::Done,
        Err(state) => state,
    };
    emitter.finish(state).await;
    state
}

// reuse-ignore: the actor loop of a photo run (APH-R7); WorkPhotos is the answer type of its port
/// Every actor of the run in turn; `Err` carries the state of an early end.
async fn walk(run: &PhotoRun, emitter: &mut Emitter) -> Result<(), ActorPhotoRunState> {
    let now = run.store.now_ms();
    write(run, |store, account| store.prune_actor_photos(account)).await?;
    if stopped(run) {
        return Err(ActorPhotoRunState::Stopped);
    }
    let limit = run.total.min(u64::from(u32::MAX)) as u32;
    let actors = run
        .store
        .missing_photo_actors(&run.account, now, limit)
        .map_err(end_state)?;
    emitter.total = actors.len() as u64;
    if actors.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = actors.iter().map(|actor| actor.entity_id).collect();
    let mut works: HashMap<i64, Vec<PhotoWorkCode>> = HashMap::new();
    for row in run
        .store
        .photo_work_codes(&run.account, &ids)
        .map_err(end_state)?
    {
        works.entry(row.entity_id).or_default().push(row);
    }

    let mut lookup = Lookup::new(run);
    for actor in actors {
        if stopped(run) {
            return Err(ActorPhotoRunState::Stopped);
        }
        let codes = actor_codes(works.get(&actor.entity_id));
        let answer = lookup.actor(&actor.name, &codes).await;
        emitter.javdb_closed |= lookup.sources.javdb_missing();
        let recorded = match answer {
            Ok(Answer::Found(photo)) => {
                let photo_at = run.store.now_ms();
                save(run, &actor, photo_at, Some(photo)).await?;
                Recorded::Found(ActorPhotoChange {
                    entity_id: actor.entity_id,
                    photo_at,
                })
            }
            // APH-R4: also an actor without any code.
            Ok(Answer::Nothing) => {
                save(run, &actor, run.store.now_ms(), None).await?;
                Recorded::None
            }
            // No row: the actor stays in the list of the next run.
            Ok(Answer::Unknown) => Recorded::Later,
            Err(state) => {
                if state == ActorPhotoRunState::Failed {
                    emitter.record(Recorded::Later);
                }
                return Err(state);
            }
        };
        emitter.record(recorded);
        emitter.maybe_running();
    }
    Ok(())
}

fn actor_codes(rows: Option<&Vec<PhotoWorkCode>>) -> Vec<(String, CodeKind)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for row in rows.into_iter().flatten() {
        if row.code.is_empty() || !seen.insert(row.code.clone()) {
            continue;
        }
        let kind = row
            .code_kind
            .as_deref()
            .and_then(CodeKind::decode)
            .unwrap_or_else(|| classify(&row.code));
        out.push((row.code.clone(), kind));
    }
    out
}
