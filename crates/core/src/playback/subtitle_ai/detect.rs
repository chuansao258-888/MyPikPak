//! SAI-R3: where a part may lie and what a file is, from its size, SHA-256 and
//! header. It opens no file; the adapter reads and hands over.

use super::{Part, PartKind, PartPlace};
use std::path::{Path, PathBuf};

/// The model folders of other programs.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ModelRoots {
    pub ollama: Option<PathBuf>,
    pub hugging_face: Option<PathBuf>,
}

impl std::fmt::Debug for ModelRoots {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelRoots").finish_non_exhaustive()
    }
}

/// The values of `OLLAMA_MODELS`, `HF_HOME` and `HF_HUB_CACHE` win over the
/// folders in the home of the user.
pub fn model_roots(
    home: Option<&Path>,
    ollama_models: Option<&Path>,
    hf_home: Option<&Path>,
    hf_hub_cache: Option<&Path>,
) -> ModelRoots {
    let set = |value: Option<&Path>| {
        value
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_path_buf)
    };
    ModelRoots {
        ollama: set(ollama_models).or_else(|| set(home).map(|home| home.join(".ollama/models"))),
        hugging_face: set(hf_hub_cache)
            .or_else(|| set(hf_home).map(|cache| cache.join("hub")))
            .or_else(|| set(home).map(|home| home.join(".cache/huggingface/hub"))),
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Look {
    File(PathBuf),
    /// `file` in every folder of `parent`.
    InEachFolder {
        parent: PathBuf,
        file: &'static str,
    },
}

impl std::fmt::Debug for Look {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::File(_) => "Look::File(..)",
            Self::InEachFolder { .. } => "Look::InEachFolder { .. }",
        })
    }
}

/// The paths of a model, in the order of the search. An engine is only in the
/// own folder, where the list of written files names it. A picked file is not
/// here: the adapter keeps it.
// reuse-ignore: PartPlace is the location enum; this builds search paths.
pub fn places(part: &Part, own: &Path, roots: &ModelRoots) -> Vec<(PartPlace, Look)> {
    if part.kind == PartKind::Engine {
        return Vec::new();
    }
    let mut found = vec![(PartPlace::Own, Look::File(own.join(part.file)))];
    if let Some(ollama) = &roots.ollama {
        let blob = ollama.join("blobs").join(format!("sha256-{}", part.sha256));
        found.push((PartPlace::Ollama, Look::File(blob)));
    }
    if let Some(hub) = &roots.hugging_face {
        for repository in part.addresses.iter().filter_map(|a| hub_folder(a)) {
            let repository = hub.join(repository);
            let blob = repository.join("blobs").join(part.sha256);
            found.push((PartPlace::HuggingFace, Look::File(blob)));
            // Without the right to make links the files lie here only.
            let snapshots = Look::InEachFolder {
                parent: repository.join("snapshots"),
                file: part.file,
            };
            found.push((PartPlace::HuggingFace, snapshots));
        }
    }
    found
}

/// `models--<owner>--<name>`, the folder of a repository in the cache.
fn hub_folder(address: &str) -> Option<String> {
    let mut steps = address.strip_prefix("https://huggingface.co/")?.split('/');
    let (owner, name) = (steps.next()?, steps.next()?);
    Some(format!("models--{owner}--{name}"))
}

/// The model of the list with this size and hash.
pub fn listed_model<'a>(catalog: &'a [Part], size: u64, sha256: &str) -> Option<&'a Part> {
    catalog.iter().find(|part| {
        part.kind == PartKind::Model && part.size_bytes == size && part.sha256 == sha256
    })
}

/// What a model of the user's own is, by its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelHeader {
    /// GGUF with the architecture `hunyuan-dense`.
    Translator,
    /// A ggml Whisper model.
    Listener,
}

const GGML_MAGIC: u32 = 0x6767_6d6c;
/// Every Whisper model hears 30 s: 1,500 steps of the audio encoder. The voice
/// detector has the same magic and another number here.
const WHISPER_AUDIO_CONTEXT: u32 = 1_500;
const TRANSLATOR_ARCHITECTURE: &[u8] = b"hunyuan-dense";

pub fn header_of(bytes: &[u8]) -> Option<ModelHeader> {
    let mut reader = Bytes(bytes);
    let magic = reader.take(4)?;
    if magic == b"GGUF" {
        return (architecture(reader)? == TRANSLATOR_ARCHITECTURE)
            .then_some(ModelHeader::Translator);
    }
    if magic != GGML_MAGIC.to_le_bytes() {
        return None;
    }
    let _vocabulary = reader.u32()?;
    (reader.u32()? == WHISPER_AUDIO_CONTEXT).then_some(ModelHeader::Listener)
}

/// The value of `general.architecture`, read after the magic of a GGUF file.
fn architecture(mut reader: Bytes<'_>) -> Option<&[u8]> {
    let _version = reader.u32()?;
    let _tensors = reader.u64()?;
    let pairs = reader.u64()?;
    for _ in 0..pairs {
        let key = reader.text()?;
        let kind = reader.u32()?;
        if key == b"general.architecture" {
            return if kind == GGUF_STRING {
                reader.text()
            } else {
                None
            };
        }
        reader.skip_value(kind)?;
    }
    None
}

const GGUF_STRING: u32 = 8;
const GGUF_ARRAY: u32 = 9;

/// The width of a value of fixed size.
fn gguf_width(kind: u32) -> Option<u64> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, length: u64) -> Option<&'a [u8]> {
        let length = usize::try_from(length).ok()?;
        let (head, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let length = self.u64()?;
        self.take(length)
    }

    fn skip_value(&mut self, kind: u32) -> Option<()> {
        match kind {
            GGUF_STRING => {
                self.text()?;
            }
            GGUF_ARRAY => {
                let element = self.u32()?;
                let count = self.u64()?;
                if element == GGUF_STRING {
                    for _ in 0..count {
                        self.text()?;
                    }
                } else {
                    self.take(gguf_width(element)?.checked_mul(count)?)?;
                }
            }
            _ => {
                self.take(gguf_width(kind)?)?;
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::subtitle_ai::{PARTS, PartId};

    fn part(id: PartId) -> &'static Part {
        PARTS.iter().find(|part| part.id == id).unwrap()
    }

    fn text(value: &str) -> Vec<u8> {
        let mut bytes = (value.len() as u64).to_le_bytes().to_vec();
        bytes.extend_from_slice(value.as_bytes());
        bytes
    }

    /// A header with an array and a number in front of the architecture.
    fn gguf(architecture: &str) -> Vec<u8> {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(0u64.to_le_bytes());
        bytes.extend(3u64.to_le_bytes());
        bytes.extend(text("general.tags"));
        bytes.extend(GGUF_ARRAY.to_le_bytes());
        bytes.extend(GGUF_STRING.to_le_bytes());
        bytes.extend(1u64.to_le_bytes());
        bytes.extend(text("chat"));
        bytes.extend(text("general.quantization_version"));
        bytes.extend(4u32.to_le_bytes());
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(text("general.architecture"));
        bytes.extend(GGUF_STRING.to_le_bytes());
        bytes.extend(text(architecture));
        bytes
    }

    fn ggml(audio_context: u32) -> Vec<u8> {
        let mut bytes = GGML_MAGIC.to_le_bytes().to_vec();
        bytes.extend(51_866u32.to_le_bytes());
        bytes.extend(audio_context.to_le_bytes());
        bytes
    }

    #[test]
    fn sai_r3_a_picked_model_is_known_by_its_header() {
        assert_eq!(
            header_of(&gguf("hunyuan-dense")),
            Some(ModelHeader::Translator)
        );
        assert_eq!(header_of(&ggml(1_500)), Some(ModelHeader::Listener));
        for other in [
            gguf("llama"),
            ggml(512),
            b"GGUF".to_vec(),
            b"PK\x03\x04 a zip".to_vec(),
            Vec::new(),
        ] {
            assert_eq!(header_of(&other), None);
        }
        let cut = gguf("hunyuan-dense");
        assert_eq!(header_of(&cut[..cut.len() - 1]), None);
    }

    #[test]
    fn sai_r3_the_search_goes_own_ollama_hugging_face() {
        let roots = model_roots(Some(Path::new("home")), None, None, None);
        let model = part(PartId::HyMt3);
        let found = places(model, Path::new("own"), &roots);
        let order: Vec<_> = found.iter().map(|(place, _)| *place).collect();
        assert_eq!(
            order,
            [
                PartPlace::Own,
                PartPlace::Ollama,
                PartPlace::HuggingFace,
                PartPlace::HuggingFace
            ]
        );
        assert_eq!(found[0].1, Look::File(Path::new("own").join(model.file)));
        assert_eq!(
            found[1].1,
            Look::File(
                Path::new("home/.ollama/models")
                    .join("blobs")
                    .join(format!("sha256-{}", model.sha256))
            )
        );
        assert_eq!(
            found[3].1,
            Look::InEachFolder {
                parent: Path::new("home/.cache/huggingface/hub")
                    .join("models--tencent--Hy-MT3-7B-GGUF")
                    .join("snapshots"),
                file: model.file,
            }
        );
        assert!(places(part(PartId::LlamaVulkan), Path::new("own"), &roots).is_empty());
    }

    #[test]
    fn sai_r3_the_variables_of_the_other_programs_count() {
        let home = Some(Path::new("home"));
        let roots = model_roots(home, Some(Path::new("o")), Some(Path::new("h")), None);
        assert_eq!(roots.ollama.as_deref(), Some(Path::new("o")));
        assert_eq!(roots.hugging_face, Some(Path::new("h").join("hub")));
        let cache = Some(Path::new("c"));
        let roots = model_roots(home, Some(Path::new("")), Some(Path::new("h")), cache);
        assert_eq!(roots.ollama, Some(Path::new("home").join(".ollama/models")));
        assert_eq!(roots.hugging_face.as_deref(), Some(Path::new("c")));
        assert_eq!(model_roots(None, None, None, None), ModelRoots::default());
    }

    #[test]
    fn sai_r3_a_found_file_counts_by_size_and_hash() {
        let turbo = part(PartId::WhisperLargeV3Turbo);
        let found = listed_model(PARTS, turbo.size_bytes, turbo.sha256).map(|p| p.id);
        assert_eq!(found, Some(PartId::WhisperLargeV3Turbo));
        assert!(listed_model(PARTS, turbo.size_bytes + 1, turbo.sha256).is_none());
        assert!(PartId::WhisperLargeV3.same_job(turbo.id));
        assert!(!PartId::WhisperLargeV3.same_job(PartId::SileroVad));
    }
}
