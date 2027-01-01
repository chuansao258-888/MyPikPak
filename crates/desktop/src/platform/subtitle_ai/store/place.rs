//! Computer-specific choices and cached hashes.

use super::*;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Place {
    pub(super) folder: PathBuf,
    pub(super) picked: Vec<PathBuf>,
    pub(super) cache: HashCache,
}

impl Store {
    pub(super) fn load_place(&self) {
        load(
            &self.place_loaded,
            &self.place_path,
            &self.folder,
            &self.picked,
            &self.cache,
        );
    }

    pub(super) async fn load_place_async(&self) -> Result<(), DomainError> {
        let loaded = self.place_loaded.clone();
        let path = self.place_path.clone();
        let folder = self.folder.clone();
        let picked = self.picked.clone();
        let cache = self.cache.clone();
        mypikpak_core::tasks::spawn_blocking(move || load(&loaded, &path, &folder, &picked, &cache))
            .await
            .map_err(|_| DomainError::StorageFailed)
    }

    pub(super) fn save_place(&self) -> Result<(), DomainError> {
        let place = Place {
            folder: mypikpak_core::sync::lock(&self.folder).clone(),
            picked: mypikpak_core::sync::lock(&self.picked).clone(),
            cache: mypikpak_core::sync::lock(&self.cache).clone(),
        };
        let bytes = serde_json::to_vec(&place).map_err(|_| DomainError::StorageFailed)?;
        let parent = self.place_path.parent().ok_or(DomainError::StorageFailed)?;
        write_beside(parent, "place.json", &bytes)
    }
}

fn load(
    loaded: &OnceLock<()>,
    path: &Path,
    folder: &Mutex<PathBuf>,
    picked: &Mutex<Vec<PathBuf>>,
    cache: &Mutex<HashCache>,
) {
    loaded.get_or_init(|| {
        let place: Place = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if !place.folder.as_os_str().is_empty() {
            *mypikpak_core::sync::lock(folder) = place.folder;
        }
        *mypikpak_core::sync::lock(picked) = place.picked;
        *mypikpak_core::sync::lock(cache) = place.cache;
    });
}
