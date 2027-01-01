//! Commands and page state of the AI subtitles (`docs/plans/subtitle-translate.md`,
//! IPC and Fields).

mod dto;
mod film;
pub(crate) mod player;
mod state;
mod subscribe;
pub(crate) mod workspace;

pub use dto::{
    SubtitleAiDownloadInputDto, SubtitleAiFolderDto, SubtitleAiPartDto, SubtitleAiPartIdDto,
    SubtitleAiPartsDto, SubtitleAiPartsErrorDto, SubtitleAiPartsStatusDto, SubtitleAiPickedFileDto,
    SubtitleAiRunDto, SubtitleAiRunErrorDto, SubtitleAiRunStatusDto, SubtitleAiRunStopInputDto,
    SubtitleAiSessionInputDto, SubtitleAiSessionOnlyInputDto, SubtitleAiStartInputDto,
    SubtitleAiStateDto, SubtitleAiStorageDto, SubtitleAiThenStartDto,
};
pub use player::{
    subtitle_ai_download, subtitle_ai_download_cancel, subtitle_ai_pick_file,
    subtitle_ai_pick_folder, subtitle_ai_retry, subtitle_ai_start, subtitle_ai_stop,
    subtitle_ai_subscribe,
};
pub use state::page_state;
pub use workspace::{subtitle_ai_parts, subtitle_ai_parts_delete, subtitle_ai_run_stop};
