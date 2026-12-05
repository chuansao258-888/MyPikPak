use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::search::{ChildPage, IndexedChild, SearchFuture, SearchIndexSource};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError::NetworkFailed,
    session::AccountScope,
};
use tokio::sync::oneshot;

// ---------------------------------------------------------------- source

#[derive(Clone)]
pub struct Dir {
    pub children: Vec<(DriveEntry, bool, bool)>,
    pub has_next: bool,
    pub loop_cursor: bool,
}

#[derive(Default)]
pub struct SpySource {
    pub trees: Mutex<HashMap<String, HashMap<String, Dir>>>,
    pub calls: AtomicUsize,
    pub fail_at: AtomicUsize,
    pub gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

impl SpySource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(
        &self,
        account: &str,
        parent: &str,
        entry: DriveEntry,
        shared: bool,
        uploaded: bool,
    ) {
        self.trees
            .lock()
            .unwrap()
            .entry(account.to_owned())
            .or_default()
            .entry(parent.to_owned())
            .or_insert(Dir {
                children: Vec::new(),
                has_next: false,
                loop_cursor: false,
            })
            .children
            .push((entry, shared, uploaded));
    }

    pub fn loop_root(&self, account: &str) {
        self.trees
            .lock()
            .unwrap()
            .entry(account.to_owned())
            .or_default()
            .insert(
                "__root__".into(),
                Dir {
                    children: Vec::new(),
                    has_next: true,
                    loop_cursor: true,
                },
            );
    }

    pub fn fail_next_call(&self) {
        self.fail_at.store(self.calls.load(Relaxed) + 1, Relaxed);
    }

    pub fn arm_gate(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered, observed) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        *self.gate.lock().unwrap() = Some((entered, release_rx));
        (observed, release_tx)
    }
}

pub fn entry(id: &str, name: &str, kind: EntryKind, modified: Option<&str>) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind,
        category: if kind == EntryKind::Folder {
            EntryCategory::Folder
        } else {
            EntryCategory::Doc
        },
        size_bytes: None,
        content_hash: None,
        modified_at: modified.map(str::to_owned),
        created_at: modified.map(str::to_owned),
        starred: false,
    }
}

impl SearchIndexSource for SpySource {
    fn list_children<'a>(
        &'a self,
        scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        let call = self.calls.fetch_add(1, Relaxed) + 1;
        Box::pin(async move {
            if self.fail_at.load(Relaxed) == call {
                self.fail_at.store(0, Relaxed);
                return Err(NetworkFailed);
            }
            let gate = self.gate.lock().unwrap().take();
            if let Some((entered, mut release)) = gate {
                let _ = entered.send(());
                let _ = tokio::time::timeout(std::time::Duration::from_secs(5), &mut release).await;
            }
            let key = parent
                .map(|id| id.0.clone())
                .unwrap_or_else(|| "__root__".into());
            let dir = self
                .trees
                .lock()
                .unwrap()
                .get(scope)
                .and_then(|dirs| dirs.get(&key).cloned());
            let Some(dir) = dir else {
                return Ok(ChildPage {
                    items: Vec::new(),
                    next_cursor: None,
                });
            };
            if dir.loop_cursor {
                return Ok(ChildPage {
                    items: Vec::new(),
                    next_cursor: Some("c".into()),
                });
            }
            let first_page = cursor.is_none();
            let items: Vec<IndexedChild> = if first_page {
                dir.children
                    .into_iter()
                    .map(|(entry, shared, uploaded)| IndexedChild {
                        entry,
                        created_at: None,
                        shared,
                        uploaded,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            Ok(ChildPage {
                items,
                next_cursor: if first_page && dir.has_next {
                    Some("next".into())
                } else {
                    None
                },
            })
        })
    }

    fn supports_shared(&self) -> bool {
        true
    }

    fn supports_uploaded(&self) -> bool {
        true
    }
}
