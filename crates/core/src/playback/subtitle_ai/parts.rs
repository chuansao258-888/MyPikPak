//! The one list of programs and models (SAI-R2 to SAI-R4). Every entry is an
//! official file with a fixed revision, its size and its SHA-256.

use super::Progress;
use mypikpak_domain::error::DomainError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartId {
    WhisperCuda,
    WhisperCpu,
    LlamaVulkan,
    SileroVad,
    WhisperLargeV3,
    WhisperLargeV3Turbo,
    HyMt3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// A zip file that is unpacked into a folder of its own.
    Engine,
    /// One file, read where it is.
    Model,
}

/// The computers that need a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Any,
    Nvidia,
    /// No NVIDIA card.
    Others,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub id: PartId,
    pub kind: PartKind,
    pub card: Card,
    /// An entry that is not a default is only found or picked, never loaded.
    pub default: bool,
    pub file: &'static str,
    pub size_bytes: u64,
    /// 64 small hexadecimal signs.
    pub sha256: &'static str,
    /// Tried in this order (SAI-R4).
    pub addresses: &'static [&'static str],
}

impl Part {
    /// Whether a computer with this card loads the part when it is missing.
    pub fn needed_by(&self, card: Card) -> bool {
        self.default && (self.card == Card::Any || self.card == card)
    }
}

impl PartId {
    /// The two listening models do the same job: a found or picked one stands in
    /// for the other (SAI-R3).
    pub fn same_job(self, other: PartId) -> bool {
        let listens = |id| matches!(id, PartId::WhisperLargeV3 | PartId::WhisperLargeV3Turbo);
        self == other || (listens(self) && listens(other))
    }
}

pub const PARTS: &[Part] = &[
    // whisper.cpp v1.9.6
    Part {
        id: PartId::WhisperCuda,
        kind: PartKind::Engine,
        card: Card::Nvidia,
        default: true,
        file: "whisper-bin-win-cuda-12.4.0-x64.zip",
        size_bytes: 735_571_214,
        sha256: "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039",
        addresses: &[
            "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-win-cuda-12.4.0-x64.zip",
        ],
    },
    Part {
        id: PartId::WhisperCpu,
        kind: PartKind::Engine,
        card: Card::Others,
        default: true,
        file: "whisper-bin-x64.zip",
        size_bytes: 9_168_428,
        sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
        addresses: &[
            "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
        ],
    },
    // llama.cpp v1.3.0
    Part {
        id: PartId::LlamaVulkan,
        kind: PartKind::Engine,
        card: Card::Any,
        default: true,
        file: "llama-b13865-bin-win-vulkan-x64.zip",
        size_bytes: 31_264_196,
        sha256: "de6308c8e95f087e4cd9189b1e26eb731738677f6e312f9fbd008eed10121305",
        addresses: &[
            "https://github.com/ggml-org/llama.cpp/releases/download/b13865/llama-b13865-bin-win-vulkan-x64.zip",
        ],
    },
    Part {
        id: PartId::SileroVad,
        kind: PartKind::Model,
        card: Card::Any,
        default: true,
        file: "ggml-silero-v6.2.0.bin",
        size_bytes: 885_098,
        sha256: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
        addresses: &[
            "https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin",
            "https://modelscope.cn/models/ggml-org/whisper-vad/resolve/master/ggml-silero-v6.2.0.bin",
        ],
    },
    Part {
        id: PartId::WhisperLargeV3,
        kind: PartKind::Model,
        card: Card::Any,
        default: true,
        file: "ggml-large-v3-q5_0.bin",
        size_bytes: 1_081_140_203,
        sha256: "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1",
        addresses: &[
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-q5_0.bin",
        ],
    },
    Part {
        id: PartId::WhisperLargeV3Turbo,
        kind: PartKind::Model,
        card: Card::Any,
        default: false,
        file: "ggml-large-v3-turbo.bin",
        size_bytes: 1_624_555_275,
        sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
        addresses: &[
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo.bin",
        ],
    },
    Part {
        id: PartId::HyMt3,
        kind: PartKind::Model,
        card: Card::Any,
        default: true,
        file: "Hy-MT3-7B-Q4_K_M.gguf",
        size_bytes: 5_145_531_232,
        sha256: "e08a5098918c6615e1a84fbe714637237bfdc832e17761bdde4bb65878eb17c9",
        addresses: &[
            "https://huggingface.co/tencent/Hy-MT3-7B-GGUF/resolve/4447cb3fa166b0a9b7219fe942a7fa979ac46423/Hy-MT3-7B-Q4_K_M.gguf",
            "https://modelscope.cn/models/Tencent-Hunyuan/Hy-MT3-7B-GGUF/resolve/master/Hy-MT3-7B-Q4_K_M.gguf",
        ],
    },
];

/// Where a part was found, in the order of the search (SAI-R3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartPlace {
    Own,
    Ollama,
    HuggingFace,
    /// `listed`: the file is the one of the list; otherwise it is a model of the
    /// user's own (「自选模型」).
    Picked {
        listed: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartState {
    Missing,
    /// In bytes.
    Downloading(Progress),
    Ready(PartPlace),
    Failed(DomainError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartStatus {
    pub id: PartId,
    pub state: PartState,
}

/// Whether a subtitle can start. The list names both listening models, and one
/// of them is enough (SAI-R3): each job needs one part that is ready. An empty
/// list means that nobody has looked yet (SAI-R4).
pub fn parts_are_ready(parts: &[PartStatus]) -> bool {
    let is_ready = |part: &PartStatus| matches!(part.state, PartState::Ready(_));
    let is_covered = |part: &PartStatus| {
        is_ready(part) || parts.iter().any(|o| o.id.same_job(part.id) && is_ready(o))
    };
    !parts.is_empty() && parts.iter().all(is_covered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn sai_r3_one_listening_model_is_enough_to_start() {
        let all = |missing: &[PartId]| -> Vec<PartStatus> {
            PARTS
                .iter()
                .map(|part| PartStatus {
                    id: part.id,
                    state: if missing.contains(&part.id) {
                        PartState::Missing
                    } else {
                        PartState::Ready(PartPlace::Own)
                    },
                })
                .collect()
        };
        assert!(parts_are_ready(&all(&[PartId::WhisperLargeV3Turbo])));
        assert!(parts_are_ready(&all(&[PartId::WhisperLargeV3])));
        assert!(!parts_are_ready(&all(&[
            PartId::WhisperLargeV3,
            PartId::WhisperLargeV3Turbo
        ])));
        assert!(!parts_are_ready(&all(&[PartId::HyMt3])));
        assert!(!parts_are_ready(&all(&[PartId::SileroVad])));
    }

    /// Its address has no fixed revision, the SHA-256 is the pin.
    const WITHOUT_REVISION: &str = "modelscope.cn";

    fn is_hex(text: &str, length: usize) -> bool {
        text.len() == length
            && text
                .bytes()
                .all(|sign| sign.is_ascii_digit() || (b'a'..=b'f').contains(&sign))
    }

    fn has_fixed_revision(host: &str, path: &str) -> bool {
        let steps: Vec<_> = path.split('/').collect();
        match (host, steps.as_slice()) {
            ("huggingface.co", [_, _, "resolve", revision, _]) => is_hex(revision, 40),
            ("github.com", [_, _, "releases", "download", tag, _]) => tag
                .strip_prefix('b')
                .is_some_and(|build| build.parse::<u32>().is_ok()),
            _ => host == WITHOUT_REVISION,
        }
    }

    fn violations(part: &Part) -> Vec<String> {
        let mut found = Vec::new();
        if part.size_bytes == 0 {
            found.push("size".to_owned());
        }
        if !is_hex(part.sha256, 64) {
            found.push("sha256".to_owned());
        }
        if part.addresses.is_empty() {
            found.push("no address".to_owned());
        }
        for address in part.addresses {
            let Some((host, path)) = address
                .strip_prefix("https://")
                .and_then(|rest| rest.split_once('/'))
            else {
                found.push(format!("not HTTPS: {address}"));
                continue;
            };
            if !has_fixed_revision(host, path) {
                found.push(format!("no fixed revision: {address}"));
            }
            if path.rsplit('/').next() != Some(part.file) {
                found.push(format!("another file: {address}"));
            }
        }
        found
    }

    #[test]
    fn sai_r4_every_part_is_pinned() {
        for part in PARTS {
            assert_eq!(violations(part), Vec::<String>::new(), "{:?}", part.id);
        }
        let ids: HashSet<_> = PARTS.iter().map(|part| part.id).collect();
        assert_eq!(ids.len(), PARTS.len(), "one entry per part");
    }

    #[test]
    fn sai_r4_a_part_that_is_not_pinned_is_refused() {
        let good = PARTS[3];
        let with = |addresses: &'static [&'static str]| Part { addresses, ..good };
        for (bad, reason) in [
            (
                Part {
                    size_bytes: 0,
                    ..good
                },
                "size",
            ),
            (
                Part {
                    sha256: "2aa269",
                    ..good
                },
                "sha256",
            ),
            (with(&[]), "no address"),
            (
                with(&["http://modelscope.cn/ggml-silero-v6.2.0.bin"]),
                "not HTTPS",
            ),
            (
                with(&[
                    "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin",
                ]),
                "no fixed revision",
            ),
            (
                with(&[
                    "https://github.com/ggml-org/whisper.cpp/releases/latest/download/ggml-silero-v6.2.0.bin",
                ]),
                "no fixed revision",
            ),
            (
                with(&["https://example.invalid/ggml-silero-v6.2.0.bin"]),
                "no fixed revision",
            ),
            (
                with(&["https://modelscope.cn/models/x/resolve/master/other.bin"]),
                "another file",
            ),
        ] {
            let found = violations(&bad);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].starts_with(reason), "{found:?}");
        }
    }

    /// The numbers of the plan: 7.0 GB with an NVIDIA card, 6.3 GB without.
    #[test]
    fn sai_r2_the_default_parts_have_the_size_of_the_plan() {
        let sum = |card| -> u64 {
            PARTS
                .iter()
                .filter(|part| part.default && (part.card == Card::Any || part.card == card))
                .map(|part| part.size_bytes)
                .sum()
        };
        assert_eq!(sum(Card::Nvidia) / 100_000_000, 69);
        assert_eq!(sum(Card::Others) / 100_000_000, 62);
    }
}
