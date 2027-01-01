//! Computer-specific choices and cached hashes.

use super::*;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Place {
    pub(super) folder: PathBuf,
    pub(super) picked: Vec<PathBuf>,
    pub(super) cache: HashCache,
}

impl Store {
    pub(super) fn save_place(&self) -> Result<(), DomainError> {
        let place = Place {
            folder: mypikpak_core::sync::lock(&self.folder).clone(),
            picked: mypikpak_core::sync::lock(&self.picked).clone(),
            cache: mypikpak_core::sync::lock(&self.cache).clone(),
        };
        let bytes = serde_json::to_vec(&place).map_err(|_| DomainError::StorageFailed)?;
        if std::fs::read(&self.place_path).ok().as_deref() == Some(bytes.as_slice()) {
            return Ok(());
        }
        let parent = self.place_path.parent().ok_or(DomainError::StorageFailed)?;
        write_beside(parent, "place.json", &bytes)
    }
}
