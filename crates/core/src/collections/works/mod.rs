mod cover;
mod subtitle_pair;
mod summary;

pub use cover::{
    Cover, CoverSource, Picture, choose_cover, is_cover_image, score_cover, standing_cover,
};
pub use subtitle_pair::{pair_subtitles, subtitle_stem};
pub use summary::{
    WorkCoverage, WorkDetail, WorkHistory, WorkProgress, WorkProgressSource, WorkRead, WorkStore,
    WorkSummary, WorkVideo,
};

mod service;
pub use service::{
    EmptyWorkProgressSource, HistoryProgressSource, SUMMARY_CHILD_LIMIT, SUMMARY_FOLDER_LIMIT,
    WorkService,
};

#[cfg(test)]
mod tests;
