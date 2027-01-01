//! Storage and discovery of subtitle AI parts.

mod delete;
mod install;
mod manifest;
mod place;
mod scan;

pub use delete::delete_owned;
use delete::delete_owned_blocking;
use manifest::{read_manifest, save_manifest, write_beside};
#[cfg(test)]
use place::Place;
#[cfg(test)]
use scan::cached_hash;
use scan::scan;

use crate::limits::SAI_MODEL_HEADER_BYTES;
use mypikpak_core::playback::subtitle_ai::{
    PartId,
    detect::{ModelHeader, header_of},
};
use mypikpak_domain::error::DomainError;
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
};

/// The files owned by the application and the models selected by the user.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub written: Vec<OwnedFile>,
    #[serde(skip)]
    pub found: Vec<PathBuf>,
    #[serde(skip)]
    pub picked: Vec<PathBuf>,
    #[serde(default)]
    pub installed: Vec<String>,
    #[serde(default)]
    pub installing: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct OwnedFile {
    pub name: PathBuf,
    pub size: u64,
    pub sha256: String,
}

/// Reads only the model header on the blocking pool.
// reuse-ignore: Identifies a model header; PartId is an enum.
pub async fn picked_part(path: PathBuf) -> Option<PartId> {
    mypikpak_core::tasks::spawn_blocking(move || {
        let file = std::fs::File::open(path).ok()?;
        let mut header = Vec::new();
        file.take(SAI_MODEL_HEADER_BYTES)
            .read_to_end(&mut header)
            .ok()?;
        match header_of(&header)? {
            ModelHeader::Listener => Some(PartId::WhisperLargeV3Turbo),
            ModelHeader::Translator => Some(PartId::HyMt3),
        }
    })
    .await
    .ok()
    .flatten()
}

use super::{cancellable, fetch, graphics, hash, unpack};
use mypikpak_core::playback::{
    PinFuture,
    subtitle_ai::{
        Card, PARTS, PartKind, PartPlace, PartState, PartStatus, Progress,
        detect::{self, Look},
        ports::{PartSpace, PartStore},
    },
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};
use tokio::sync::{Mutex as AsyncMutex, watch};

/// Resolves an opaque native-dialog grant to its path.
pub trait PartGrants: Send + Sync {
    fn folder(&self, grant: &str) -> Result<PathBuf, DomainError>;
    fn file(&self, grant: &str) -> Result<PathBuf, DomainError>;
}

/// Resolves ready parts (own, found, or picked) to their paths on disk (SAI-R3).
pub trait EnginePaths: Send + Sync {
    /// Returns the unpacked directory for an engine, or the file itself for a model.
    fn ready_path(&self, part: PartId) -> Option<PathBuf>;
}

type HashCache = HashMap<PathBuf, (u64, SystemTime, String)>;

pub struct Store {
    folder: Arc<Mutex<PathBuf>>,
    grants: Arc<dyn PartGrants>,
    http: Arc<dyn fetch::PartHttp>,
    cache: Arc<Mutex<HashCache>>,
    paths: Arc<Mutex<HashMap<PartId, PathBuf>>>,
    state: watch::Sender<Vec<PartStatus>>,
    operation: AsyncMutex<()>,
    place_path: PathBuf,
    place_loaded: Arc<OnceLock<()>>,
    picked: Arc<Mutex<Vec<PathBuf>>>,
    card: watch::Sender<Option<Card>>,
}

/// The card is read once for the whole program (F2).
static PROGRAM_CARD: OnceLock<Card> = OnceLock::new();

impl Store {
    pub fn new(
        folder: PathBuf,
        grants: Arc<dyn PartGrants>,
        http: Arc<dyn fetch::PartHttp>,
    ) -> Self {
        let (state, _) = watch::channel(Vec::new());
        let (card, _) = watch::channel(None);
        let place_path = folder.join("subtitle_ai").join("place.json");
        Self {
            folder: Arc::new(Mutex::new(folder)),
            grants,
            http,
            cache: Arc::new(Mutex::new(HashMap::new())),
            paths: Arc::new(Mutex::new(HashMap::new())),
            state,
            operation: AsyncMutex::new(()),
            place_path,
            place_loaded: Arc::new(OnceLock::new()),
            picked: Arc::new(Mutex::new(Vec::new())),
            card,
        }
    }

    /// Reads the card once per program, on a blocking thread, and keeps it.
    fn start_card_read(&self) {
        if let Some(card) = PROGRAM_CARD.get().copied() {
            self.card.send_replace(Some(card));
            return;
        }
        if self.card.borrow().is_some() {
            return;
        }
        let sender = self.card.clone();
        drop(mypikpak_core::tasks::spawn_blocking(move || {
            let card = *PROGRAM_CARD.get_or_init(|| graphics::card_of(graphics::nvidia_memory()));
            sender.send_replace(Some(card));
        }));
    }

    /// The kept card, once the one read of this program has ended.
    async fn known_card(&self) -> Card {
        self.start_card_read();
        let mut card = self.card.subscribe();
        match card.wait_for(Option::is_some).await {
            Ok(known) => known.unwrap_or(Card::Others),
            Err(_) => Card::Others,
        }
    }

    fn base(&self, grant: Option<&str>) -> Result<PathBuf, DomainError> {
        match grant {
            Some(id) => self.grants.folder(id),
            None => Ok(mypikpak_core::sync::lock(&self.folder).clone()),
        }
    }

    fn replace_scan(&self, statuses: Vec<PartStatus>, found_paths: HashMap<PartId, PathBuf>) {
        *mypikpak_core::sync::lock(&self.paths) = found_paths;
        self.state.send_replace(statuses);
    }
}

impl EnginePaths for Store {
    fn ready_path(&self, part: PartId) -> Option<PathBuf> {
        self.load_place();
        let paths = mypikpak_core::sync::lock(&self.paths);
        paths.get(&part).cloned().or_else(|| {
            paths
                .iter()
                .find(|(id, _)| id.same_job(part))
                .map(|(_, path)| path.clone())
        })
    }
}

struct ResetOnDrop {
    sender: watch::Sender<Vec<PartStatus>>,
    id: PartId,
    active: bool,
}

impl ResetOnDrop {
    fn done(mut self) {
        self.active = false;
    }

    fn fail(mut self, error: DomainError) {
        self.active = false;
        self.sender.send_modify(|states| {
            if let Some(s) = states.iter_mut().find(|s| s.id == self.id) {
                s.state = PartState::Failed(error);
            }
        });
    }
}

impl Drop for ResetOnDrop {
    fn drop(&mut self) {
        if self.active {
            let id = self.id;
            self.sender.send_modify(|states| {
                if let Some(s) = states
                    .iter_mut()
                    .find(|s| s.id == id && matches!(s.state, PartState::Downloading(_)))
                {
                    s.state = PartState::Missing;
                }
            });
        }
    }
}

impl PartStore for Store {
    fn watch(&self) -> watch::Receiver<Vec<PartStatus>> {
        self.state.subscribe()
    }
    fn detect(&self) -> PinFuture<'_, Result<(), DomainError>> {
        Box::pin(async move {
            self.load_place_async().await?;
            let Ok(_guard) = self.operation.try_lock() else {
                return Ok(());
            };
            let root = self.base(None)?.join("MyPikPak-AI");
            let cache = self.cache.clone();
            let picked = mypikpak_core::sync::lock(&self.picked).clone();
            let card = self.known_card().await;
            let (state, found_paths) =
                cancellable(move |cancelled| scan(&root, &cache, &picked, cancelled, card)).await?;
            self.save_place()?;
            self.replace_scan(state, found_paths);
            Ok(())
        })
    }
    // reuse-ignore: the PartStore port: free and needed bytes at the place of the parts
    fn space<'a>(
        &'a self,
        folder: Option<&'a str>,
    ) -> PinFuture<'a, Result<PartSpace, DomainError>> {
        Box::pin(async move {
            self.load_place_async().await?;
            let root = self.base(folder)?.join("MyPikPak-AI");
            let statuses = self.state.borrow().clone();
            let card = self.card();
            cancellable(move |_| {
                let needed_bytes = PARTS
                    .iter()
                    .filter(|p| {
                        p.needed_by(card)
                            && !statuses.iter().any(|s| {
                                s.id.same_job(p.id) && matches!(s.state, PartState::Ready(_))
                            })
                    })
                    .map(|p| {
                        if p.kind == PartKind::Engine {
                            p.size_bytes
                                .saturating_mul(crate::limits::SAI_ENGINE_SPACE_FACTOR)
                        } else {
                            p.size_bytes
                        }
                    })
                    .sum();
                Ok(PartSpace {
                    free_bytes: fetch::free_bytes(&root).ok_or(DomainError::StorageFailed)?,
                    needed_bytes,
                })
            })
            .await
        })
    }
    // reuse-ignore: Coordinates part installation; fetch transfers a single file.
    fn download<'a>(&'a self, folder: Option<&'a str>) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            self.load_place_async().await?;
            let _guard = self.operation.lock().await;
            let base = self.base(folder)?;
            *mypikpak_core::sync::lock(&self.folder) = base.clone();
            self.save_place()?;
            let root = base.join("MyPikPak-AI");
            let scan_root = root.clone();
            let cache = self.cache.clone();
            let picked = mypikpak_core::sync::lock(&self.picked).clone();
            let card = self.known_card().await;
            let (statuses, found_paths) =
                cancellable(move |c| scan(&scan_root, &cache, &picked, c, card)).await?;
            self.save_place()?;
            self.replace_scan(statuses, found_paths);
            for part in PARTS.iter().filter(|p| p.needed_by(card)) {
                if self
                    .state
                    .borrow()
                    .iter()
                    .any(|s| s.id.same_job(part.id) && matches!(s.state, PartState::Ready(_)))
                {
                    continue;
                }
                let destination = root.join(part.file);
                let prepare_root = root.clone();
                let prepare_part = *part;
                cancellable(move |cancelled| {
                    install::prepare(&prepare_root, prepare_part, cancelled)
                })
                .await?;
                let sender = self.state.clone();
                let id = part.id;
                let total = part.size_bytes;
                let reset = ResetOnDrop {
                    sender: self.state.clone(),
                    id,
                    active: true,
                };
                let progress = Arc::new(move |done| {
                    sender.send_modify(|states| {
                        if let Some(s) = states.iter_mut().find(|s| s.id == id) {
                            s.state = PartState::Downloading(Progress { done, total });
                        }
                    });
                });
                let wanted = fetch::Wanted {
                    addresses: part.addresses,
                    size: part.size_bytes,
                    sha256: part.sha256,
                    destination: &destination,
                };
                if let Err(error) =
                    fetch::fetch(&self.http, fetch::FetchRules::default(), &wanted, progress).await
                {
                    reset.fail(error);
                    return Err(error);
                }
                let root2 = root.clone();
                let dest = destination.clone();
                let part = *part;
                if let Err(error) =
                    cancellable(move |c| install::finish(&root2, &dest, part, c)).await
                {
                    reset.fail(error);
                    return Err(error);
                }
                self.state.send_modify(|states| {
                    if let Some(s) = states.iter_mut().find(|s| s.id == id) {
                        s.state = PartState::Ready(PartPlace::Own);
                    }
                });
                let ready_path = if part.kind == PartKind::Engine {
                    root.join(format!("{}.files", part.file))
                } else {
                    destination
                };
                mypikpak_core::sync::lock(&self.paths).insert(id, ready_path);
                reset.done();
            }
            Ok(())
        })
    }
    fn use_picked<'a>(
        &'a self,
        part: PartId,
        file: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            self.load_place_async().await?;
            let _guard = self
                .operation
                .try_lock()
                .map_err(|_| DomainError::RequestConflict)?;
            let path = self.grants.file(file)?;
            if !picked_part(path.clone())
                .await
                .is_some_and(|id| id.same_job(part))
            {
                return Err(DomainError::InvalidInput);
            }
            {
                let mut picked = mypikpak_core::sync::lock(&self.picked);
                if !picked.contains(&path) {
                    picked.push(path);
                }
            }
            self.save_place()?;
            let root = self.base(None)?.join("MyPikPak-AI");
            let cache = self.cache.clone();
            let picked = mypikpak_core::sync::lock(&self.picked).clone();
            let card = self.known_card().await;
            let (statuses, found_paths) =
                cancellable(move |c| scan(&root, &cache, &picked, c, card)).await?;
            self.save_place()?;
            self.replace_scan(statuses, found_paths);
            Ok(())
        })
    }
    // reuse-ignore: Deletes owned subtitle parts; stage writes scraped images.
    fn delete_downloaded(&self) -> PinFuture<'_, Result<(), DomainError>> {
        Box::pin(async move {
            self.load_place_async().await?;
            let _guard = self
                .operation
                .try_lock()
                .map_err(|_| DomainError::RequestConflict)?;
            let root = self.base(None)?.join("MyPikPak-AI");
            let cache = self.cache.clone();
            let picked = mypikpak_core::sync::lock(&self.picked).clone();
            let card = self.known_card().await;
            let (statuses, found_paths) = cancellable(move |c| {
                let mut m = read_manifest(&root)?;
                m.picked = picked.clone();
                delete_owned_blocking(&root, &m)?;
                for name in m.installing.iter().chain(&m.installed) {
                    if !PARTS.iter().any(|part| part.file == name) {
                        continue;
                    }
                    let destination = root.join(name);
                    for path in [destination.clone(), fetch::part_path(&destination)] {
                        if path.exists() && !picked.contains(&path) {
                            std::fs::remove_file(path).map_err(|_| DomainError::StorageFailed)?;
                        }
                    }
                    if m.installing.contains(name) {
                        install::remove_unpacking(&root, name)?;
                    }
                }
                m.written.clear();
                m.installed.clear();
                m.installing.clear();
                match std::fs::remove_file(root.join("parts.json")) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err(DomainError::StorageFailed),
                }
                let _ = std::fs::remove_dir(&root);
                scan(&root, &cache, &picked, c, card)
            })
            .await?;
            self.save_place()?;
            self.replace_scan(statuses, found_paths);
            Ok(())
        })
    }
    fn folder_path(&self) -> String {
        self.base(None)
            .map(|base| base.join("MyPikPak-AI").to_string_lossy().into_owned())
            .unwrap_or_default()
    }
    // reuse-ignore: PartStore port method; Card is the graphics kind of the parts table
    fn card(&self) -> mypikpak_core::playback::subtitle_ai::Card {
        self.card
            .borrow()
            .or_else(|| PROGRAM_CARD.get().copied())
            .unwrap_or(Card::Others)
    }
    fn installed_bytes(&self) -> u64 {
        let Ok(root) = self.base(None).map(|base| base.join("MyPikPak-AI")) else {
            return 0;
        };
        read_manifest(&root)
            .map(|manifest| manifest.written.iter().map(|file| file.size).sum())
            .unwrap_or(0)
    }
    fn identify_picked<'a>(
        &'a self,
        file: &'a str,
    ) -> PinFuture<'a, Result<Option<PartId>, DomainError>> {
        Box::pin(async move {
            let path = self.grants.file(file)?;
            Ok(picked_part(path).await)
        })
    }
}

#[cfg(test)]
pub(in crate::platform::subtitle_ai) struct FileGrant(pub PathBuf);

#[cfg(test)]
impl PartGrants for FileGrant {
    fn folder(&self, _: &str) -> Result<PathBuf, DomainError> {
        Err(DomainError::InvalidInput)
    }
    fn file(&self, _: &str) -> Result<PathBuf, DomainError> {
        Ok(self.0.clone())
    }
}

/// Grants that refuse every id. Tests of the card and of a stalled download share it.
#[cfg(test)]
pub(crate) struct ClosedGrants;

#[cfg(test)]
impl PartGrants for ClosedGrants {
    fn folder(&self, _: &str) -> Result<PathBuf, DomainError> {
        Err(DomainError::InvalidInput)
    }
    fn file(&self, _: &str) -> Result<PathBuf, DomainError> {
        Err(DomainError::InvalidInput)
    }
}

/// HTTP that never answers a part. Tests that only read the card share it.
#[cfg(test)]
pub(crate) struct ClosedHttp;

#[cfg(test)]
impl fetch::PartHttp for ClosedHttp {
    fn get<'a>(
        &'a self,
        _: &'a str,
        _: u64,
    ) -> PinFuture<'a, Result<fetch::PartResponse, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

#[cfg(test)]
mod tests;
