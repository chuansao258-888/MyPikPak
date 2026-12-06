//! VWR-B19 automatic subtitle candidates, selection, fetching and menu.
mod attach;
mod candidates;
mod cloud;
mod explicit;
mod menu;
mod runner;
mod select;
mod server;
mod session;

pub use candidates::{
    SubtitleCandidate, SubtitleCandidateKind, embedded_candidates, embedded_remember_key,
    pair_cloud_candidates,
};
pub use cloud::{SubtitleTextCache, decode_auto_subtitle};
pub use select::{SubtitleChoice, choose_subtitle, selection_rank};
