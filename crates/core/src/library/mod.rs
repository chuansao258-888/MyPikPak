mod code;
mod discover;
mod ports;
mod service;
mod sync_queue;
use unicode_normalization::UnicodeNormalization;

/// Fold facet search text exactly like the indexed `folded_name` values.
pub fn fold_facet_query(value: &str) -> String {
    value
        .nfkc()
        .flat_map(char::to_lowercase)
        .filter(|character| !character.is_whitespace())
        .collect()
}

pub use code::extract_code;
pub use discover::{DiscoveryDiff, apply_discovery_diff, discovery_diff};
pub use ports::LibraryStore;
pub use service::LibraryService;
pub use sync_queue::LibrarySyncQueue;
