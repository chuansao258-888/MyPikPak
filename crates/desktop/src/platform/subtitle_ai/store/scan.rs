//! Read-only discovery of parts.

use super::*;
use std::sync::atomic::AtomicBool;

pub(super) fn cached_hash(
    path: &Path,
    cache: &Mutex<HashCache>,
    cancelled: &AtomicBool,
) -> Result<Option<(u64, String)>, DomainError> {
    let meta = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => m,
        _ => return Ok(None),
    };
    let modified = meta.modified().map_err(|_| DomainError::StorageFailed)?;
    let size = meta.len();
    if let Some((_, _, hash)) = mypikpak_core::sync::lock(cache)
        .get(path)
        .filter(|(s, m, _)| *s == size && *m == modified)
    {
        return Ok(Some((size, hash.clone())));
    }
    let hash = hash::file_sha256_blocking(path, cancelled)?;
    mypikpak_core::sync::lock(cache).insert(path.to_path_buf(), (size, modified, hash.clone()));
    Ok(Some((size, hash)))
}

// reuse-ignore: Scans files and verifies hashes; places only builds search paths.
pub(super) fn scan(
    root: &Path,
    cache: &Mutex<HashCache>,
    picked: &[PathBuf],
    cancelled: &AtomicBool,
    card: mypikpak_core::playback::subtitle_ai::Card,
) -> Result<(Vec<PartStatus>, HashMap<PartId, PathBuf>), DomainError> {
    let manifest = read_manifest(root)?;
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let ollama = std::env::var_os("OLLAMA_MODELS").map(PathBuf::from);
    let hf = std::env::var_os("HF_HOME").map(PathBuf::from);
    let hub = std::env::var_os("HF_HUB_CACHE").map(PathBuf::from);
    let roots = detect::model_roots(
        home.as_deref(),
        ollama.as_deref(),
        hf.as_deref(),
        hub.as_deref(),
    );
    let mut result = Vec::new();
    let mut paths = HashMap::new();
    for part in PARTS {
        if part.kind == PartKind::Engine {
            if part.needed_by(card) {
                let files: Vec<_> = manifest
                    .written
                    .iter()
                    .filter(|f| f.name.starts_with(format!("{}.files", part.file)))
                    .collect();
                let mut valid =
                    manifest.installed.iter().any(|id| id == part.file) && !files.is_empty();
                for file in files {
                    if file.name.as_os_str().is_empty()
                        || !file
                            .name
                            .components()
                            .all(|c| matches!(c, Component::Normal(_)))
                    {
                        valid = false;
                        continue;
                    }
                    let path = root.join(&file.name);
                    if !path
                        .canonicalize()
                        .ok()
                        .zip(root.canonicalize().ok())
                        .is_some_and(|(path, root)| path.starts_with(root))
                    {
                        valid = false;
                        continue;
                    }
                    valid &= cached_hash(&path, cache, cancelled)?
                        .is_some_and(|(size, hash)| size == file.size && hash == file.sha256);
                }
                if valid {
                    paths.insert(part.id, root.join(format!("{}.files", part.file)));
                }
                result.push(PartStatus {
                    id: part.id,
                    state: if valid {
                        PartState::Ready(PartPlace::Own)
                    } else {
                        PartState::Missing
                    },
                });
            }
            continue;
        }
        let mut state = PartState::Missing;
        let mut found_path: Option<PathBuf> = None;
        'places: for (place, look) in detect::places(part, root, &roots) {
            let candidates: Vec<PathBuf> = match look {
                Look::File(path) => vec![path],
                Look::InEachFolder { parent, file } => std::fs::read_dir(parent)
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .map(|e| e.path().join(file))
                    .collect(),
            };
            for path in candidates {
                if std::fs::metadata(&path).is_ok_and(|m| m.len() == part.size_bytes)
                    && cached_hash(&path, cache, cancelled)?
                        .is_some_and(|(size, hash)| size == part.size_bytes && hash == part.sha256)
                {
                    if place == PartPlace::Own
                        && !manifest
                            .written
                            .iter()
                            .any(|file| root.join(&file.name) == path)
                    {
                        continue;
                    }
                    found_path = Some(path);
                    state = PartState::Ready(place);
                    break 'places;
                }
            }
        }
        if matches!(state, PartState::Missing) {
            for path in picked {
                let mut bytes = Vec::new();
                if std::fs::File::open(path)
                    .and_then(|f| f.take(SAI_MODEL_HEADER_BYTES).read_to_end(&mut bytes))
                    .is_ok()
                {
                    let id = match header_of(&bytes) {
                        Some(ModelHeader::Listener) => Some(PartId::WhisperLargeV3Turbo),
                        Some(ModelHeader::Translator) => Some(PartId::HyMt3),
                        None => None,
                    };
                    if id.is_some_and(|id| id.same_job(part.id)) {
                        found_path = Some(path.clone());
                        state = PartState::Ready(PartPlace::Picked { listed: false });
                        break;
                    }
                }
            }
        }
        if let Some(path) = found_path {
            paths.insert(part.id, path);
        }
        result.push(PartStatus { id: part.id, state });
    }
    Ok((result, paths))
}
