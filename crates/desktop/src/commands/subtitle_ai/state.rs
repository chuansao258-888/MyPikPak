//! The one state the player page reads. SAI-R8: no line of the film, and no path
//! except `folder` of the own folder of the parts.

use super::dto::{
    SubtitleAiPartDto, SubtitleAiPartIdDto, SubtitleAiPartsDto, SubtitleAiPartsErrorDto,
    SubtitleAiPartsStatusDto, SubtitleAiRunDto, SubtitleAiRunErrorDto, SubtitleAiRunStatusDto,
    SubtitleAiStateDto,
};
use mypikpak_core::playback::subtitle_ai::{
    Card, PARTS, Part, PartId, PartKind, PartPlace, PartState, PartStatus, Progress, RunSnapshot,
    RunState, ports::PartSpace,
};
use mypikpak_domain::error::DomainError;

const DEFAULT_TARGET: &str = "zh";

/// Builds the page state from the watch values of a run and of the parts.
/// `folder` is the own folder of the parts. `low_battery`: the last start was
/// refused (SAI-R9); it shows as a failed run.
pub fn page_state(
    run: Option<&RunSnapshot>,
    parts: &[PartStatus],
    space: PartSpace,
    card: Card,
    target: &str,
    folder: &str,
    low_battery: bool,
) -> SubtitleAiStateDto {
    let target = if target.is_empty() {
        DEFAULT_TARGET
    } else {
        target
    };
    SubtitleAiStateDto {
        target: target.to_owned(),
        run: run_dto(run, card, target, low_battery),
        parts: parts_dto(parts, space, card, folder),
    }
}

fn run_dto(
    run: Option<&RunSnapshot>,
    card: Card,
    target: &str,
    low_battery: bool,
) -> Option<SubtitleAiRunDto> {
    if low_battery {
        return Some(SubtitleAiRunDto {
            run_id: run.map(|run| run.request_id.clone()).unwrap_or_default(),
            status: SubtitleAiRunStatusDto::Failed,
            source_lang: run
                .and_then(|run| run.source.as_ref().map(|code| code.as_str().to_owned())),
            target_lang: run
                .map(|run| run.key.target.as_str().to_owned())
                .unwrap_or_else(|| target.to_owned()),
            done_until_ms: run.map(|run| run.progress.done).unwrap_or(0),
            percent: run.map(|run| percent_of(run.progress)).unwrap_or(0),
            slow: card != Card::Nvidia,
            file_name: run.and_then(|run| run.file_name.clone()),
            error: Some(SubtitleAiRunErrorDto::Battery),
        });
    }
    let run = run?;
    let (status, error) = run_words(run);
    Some(SubtitleAiRunDto {
        run_id: run.request_id.clone(),
        status,
        source_lang: run.source.as_ref().map(|code| code.as_str().to_owned()),
        target_lang: run.key.target.as_str().to_owned(),
        done_until_ms: run.progress.done,
        percent: percent_of(run.progress),
        slow: card != Card::Nvidia,
        file_name: if status == SubtitleAiRunStatusDto::Done {
            run.file_name.clone()
        } else {
            None
        },
        error,
    })
}

fn run_words(run: &RunSnapshot) -> (SubtitleAiRunStatusDto, Option<SubtitleAiRunErrorDto>) {
    match run.state {
        RunState::Waiting if run.progress.done == 0 && run.line_count == 0 => {
            (SubtitleAiRunStatusDto::Queued, None)
        }
        RunState::Waiting => (SubtitleAiRunStatusDto::Waiting, None),
        RunState::Listening => (SubtitleAiRunStatusDto::Listening, None),
        RunState::Translating => (SubtitleAiRunStatusDto::Translating, None),
        RunState::Stopped => (SubtitleAiRunStatusDto::Stopped, None),
        RunState::Uploading => (SubtitleAiRunStatusDto::Uploading, None),
        RunState::UploadFailed => (
            SubtitleAiRunStatusDto::Failed,
            Some(SubtitleAiRunErrorDto::Upload),
        ),
        RunState::Done => (SubtitleAiRunStatusDto::Done, None),
        RunState::Failed(error) => (SubtitleAiRunStatusDto::Failed, Some(run_error(error))),
    }
}

fn run_error(error: DomainError) -> SubtitleAiRunErrorDto {
    match error {
        DomainError::SourceUnreadable
        | DomainError::SubtitleUnavailable
        | DomainError::TransferSourceExpired
        | DomainError::PlaybackOpenTimeout => SubtitleAiRunErrorDto::Sound,
        DomainError::DriveSpaceFull => SubtitleAiRunErrorDto::Space,
        DomainError::NetworkFailed
        | DomainError::DriveTimeout
        | DomainError::RateLimited
        | DomainError::RateLimitedFor(_) => SubtitleAiRunErrorDto::Network,
        _ => SubtitleAiRunErrorDto::Engine,
    }
}

// reuse-ignore: maps watch values to the page DTO; PartStore::space reads the disk
fn parts_dto(
    parts: &[PartStatus],
    space: PartSpace,
    card: Card,
    folder: &str,
) -> SubtitleAiPartsDto {
    let items = page_parts(parts, card);
    let total_bytes: u64 = items.iter().map(|item| item.bytes).sum();
    let missing_bytes: u64 = items
        .iter()
        .filter(|item| !item.present)
        .map(|item| item.bytes)
        .sum();
    let downloading = parts
        .iter()
        .any(|part| matches!(part.state, PartState::Downloading(_)));
    let failed = parts.iter().find_map(|part| match part.state {
        PartState::Failed(error) => Some(parts_error(error)),
        _ => None,
    });
    let status = if parts.is_empty() {
        SubtitleAiPartsStatusDto::Checking
    } else if downloading {
        SubtitleAiPartsStatusDto::Downloading
    } else if failed.is_some() {
        SubtitleAiPartsStatusDto::Failed
    } else if missing_bytes == 0 {
        SubtitleAiPartsStatusDto::Ready
    } else {
        SubtitleAiPartsStatusDto::Missing
    };
    let done_bytes = if downloading {
        downloaded_bytes(parts, card)
    } else {
        total_bytes.saturating_sub(missing_bytes)
    };
    SubtitleAiPartsDto {
        status,
        items,
        total_bytes,
        missing_bytes,
        done_bytes,
        free_bytes: space.free_bytes,
        folder: folder.to_owned(),
        nvidia: card == Card::Nvidia,
        error: if status == SubtitleAiPartsStatusDto::Failed {
            failed
        } else {
            None
        },
    }
}

// reuse-ignore: groups PARTS into the three page items; PARTS is the catalog
fn page_parts(parts: &[PartStatus], card: Card) -> Vec<SubtitleAiPartDto> {
    [
        SubtitleAiPartIdDto::Listen,
        SubtitleAiPartIdDto::Translate,
        SubtitleAiPartIdDto::Engine,
    ]
    .into_iter()
    .map(|id| {
        let members: Vec<&Part> = PARTS
            .iter()
            .filter(|part| match id {
                SubtitleAiPartIdDto::Listen => part.id.same_job(PartId::WhisperLargeV3),
                SubtitleAiPartIdDto::Translate => part.id == PartId::HyMt3,
                SubtitleAiPartIdDto::Engine => {
                    part.id == PartId::SileroVad
                        || (part.kind == PartKind::Engine && part.needed_by(card))
                }
            })
            .collect();
        let present = match id {
            SubtitleAiPartIdDto::Listen => parts.iter().any(|status| {
                status.id.same_job(PartId::WhisperLargeV3)
                    && matches!(status.state, PartState::Ready(_))
            }),
            SubtitleAiPartIdDto::Translate => parts.iter().any(|status| {
                status.id.same_job(PartId::HyMt3) && matches!(status.state, PartState::Ready(_))
            }),
            SubtitleAiPartIdDto::Engine => members.iter().all(|part| {
                parts.iter().any(|status| {
                    status.id.same_job(part.id) && matches!(status.state, PartState::Ready(_))
                })
            }),
        };
        SubtitleAiPartDto {
            id,
            bytes: group_bytes(id, &members, parts),
            present,
            custom: members.iter().any(|part| picked_unlisted(part.id, parts)),
        }
    })
    .collect()
}

fn group_bytes(id: SubtitleAiPartIdDto, members: &[&Part], parts: &[PartStatus]) -> u64 {
    if id != SubtitleAiPartIdDto::Listen {
        return members.iter().map(|part| part.size_bytes).sum();
    }
    if let Some(ready) = parts.iter().find(|status| {
        status.id.same_job(PartId::WhisperLargeV3) && matches!(status.state, PartState::Ready(_))
    }) {
        return PARTS
            .iter()
            .find(|part| part.id == ready.id)
            .map(|part| part.size_bytes)
            .unwrap_or(0);
    }
    members
        .iter()
        .find(|part| part.default)
        .map(|part| part.size_bytes)
        .unwrap_or(0)
}

fn picked_unlisted(id: PartId, parts: &[PartStatus]) -> bool {
    parts.iter().any(|status| {
        status.id.same_job(id)
            && matches!(
                status.state,
                PartState::Ready(PartPlace::Picked { listed: false })
            )
    })
}

fn downloaded_bytes(parts: &[PartStatus], card: Card) -> u64 {
    listen_bytes(parts) + counted_bytes(PartId::HyMt3, parts) + engine_bytes(parts, card)
}

fn listen_bytes(parts: &[PartStatus]) -> u64 {
    if let Some(ready) = parts.iter().find(|status| {
        status.id.same_job(PartId::WhisperLargeV3) && matches!(status.state, PartState::Ready(_))
    }) {
        return part_size(ready.id);
    }
    parts
        .iter()
        .find_map(|status| match status {
            PartStatus {
                id,
                state: PartState::Downloading(Progress { done, .. }),
            } if id.same_job(PartId::WhisperLargeV3) => Some((*done).min(part_size(*id))),
            _ => None,
        })
        .unwrap_or(0)
}

fn engine_bytes(parts: &[PartStatus], card: Card) -> u64 {
    PARTS
        .iter()
        .filter(|part| {
            part.id == PartId::SileroVad || (part.kind == PartKind::Engine && part.needed_by(card))
        })
        .map(|part| counted_bytes(part.id, parts))
        .sum()
}

fn counted_bytes(id: PartId, parts: &[PartStatus]) -> u64 {
    match parts.iter().find(|status| status.id.same_job(id)) {
        Some(PartStatus {
            state: PartState::Ready(_),
            ..
        }) => part_size(id),
        Some(PartStatus {
            id: found,
            state: PartState::Downloading(Progress { done, .. }),
        }) => (*done).min(part_size(*found)),
        _ => 0,
    }
}

fn part_size(id: PartId) -> u64 {
    PARTS
        .iter()
        .find(|part| part.id == id)
        .map(|part| part.size_bytes)
        .unwrap_or(0)
}

fn parts_error(error: DomainError) -> SubtitleAiPartsErrorDto {
    match error {
        DomainError::NetworkFailed
        | DomainError::DriveTimeout
        | DomainError::RateLimited
        | DomainError::RateLimitedFor(_) => SubtitleAiPartsErrorDto::Network,
        DomainError::DriveSpaceFull => SubtitleAiPartsErrorDto::Space,
        DomainError::FileFailed => SubtitleAiPartsErrorDto::Hash,
        _ => SubtitleAiPartsErrorDto::Folder,
    }
}

fn percent_of(progress: Progress) -> u8 {
    let percent = progress
        .done
        .saturating_mul(100)
        .checked_div(progress.total)
        .unwrap_or(0)
        .min(100);
    u8::try_from(percent).unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::subtitle_ai::dto::{
        SubtitleAiPartsErrorDto, SubtitleAiPartsStatusDto, SubtitleAiRunErrorDto,
        SubtitleAiRunStatusDto,
    };
    use mypikpak_core::playback::subtitle_ai::{LanguageCode, RunKey};
    use mypikpak_domain::playback::EntryId;

    fn language(code: &str) -> LanguageCode {
        LanguageCode::parse(code).expect("language")
    }

    fn snapshot(state: RunState, done: u64, lines: usize) -> RunSnapshot {
        RunSnapshot {
            request_id: "run-1".into(),
            key: RunKey {
                account: "acc".into(),
                entry: EntryId("e".into()),
                target: language("zh"),
            },
            source: Some(language("ja")),
            state,
            progress: Progress { done, total: 4_000 },
            line_count: lines,
            file_name: None,
        }
    }

    fn ready(id: PartId) -> PartStatus {
        PartStatus {
            id,
            state: PartState::Ready(PartPlace::Own),
        }
    }

    fn all_ready(card: Card) -> Vec<PartStatus> {
        PARTS
            .iter()
            .filter(|part| part.needed_by(card) || part.id.same_job(PartId::WhisperLargeV3))
            .map(|part| ready(part.id))
            .collect()
    }

    fn space() -> PartSpace {
        PartSpace {
            free_bytes: 20_000_000_000,
            needed_bytes: 0,
        }
    }

    fn json_of(state: &SubtitleAiStateDto) -> String {
        serde_json::to_string(state).expect("json")
    }

    #[test]
    fn sai_ipc_every_state_has_its_words() {
        let folder = "D:\\MyPikPak-AI";
        let ready_parts = all_ready(Card::Nvidia);
        let cases = [
            (RunState::Waiting, 0, 0, "queued", None),
            (RunState::Listening, 100, 1, "listening", None),
            (RunState::Translating, 200, 2, "translating", None),
            (RunState::Waiting, 200, 2, "waiting", None),
            (RunState::Uploading, 4_000, 8, "uploading", None),
            (RunState::Done, 4_000, 8, "done", None),
            (RunState::Stopped, 200, 2, "stopped", None),
            (
                RunState::Failed(DomainError::SourceUnreadable),
                0,
                0,
                "failed",
                Some("sound"),
            ),
            (
                RunState::Failed(DomainError::LaunchFailed),
                0,
                0,
                "failed",
                Some("engine"),
            ),
            (RunState::UploadFailed, 4_000, 8, "failed", Some("upload")),
            (
                RunState::Failed(DomainError::DriveSpaceFull),
                0,
                0,
                "failed",
                Some("space"),
            ),
            (
                RunState::Failed(DomainError::NetworkFailed),
                0,
                0,
                "failed",
                Some("network"),
            ),
        ];
        for (run_state, done, lines, status, error) in cases {
            let run = snapshot(run_state, done, lines);
            let state = page_state(
                Some(&run),
                &ready_parts,
                space(),
                Card::Nvidia,
                "zh-Hant",
                folder,
                false,
            );
            let json = json_of(&state);
            assert!(json.contains(&format!("\"status\":\"{status}\"")), "{json}");
            assert_eq!(state.target, "zh-Hant");
            assert_eq!(
                state.run.as_ref().map(|run| run.status),
                Some(match status {
                    "queued" => SubtitleAiRunStatusDto::Queued,
                    "listening" => SubtitleAiRunStatusDto::Listening,
                    "translating" => SubtitleAiRunStatusDto::Translating,
                    "waiting" => SubtitleAiRunStatusDto::Waiting,
                    "uploading" => SubtitleAiRunStatusDto::Uploading,
                    "done" => SubtitleAiRunStatusDto::Done,
                    "stopped" => SubtitleAiRunStatusDto::Stopped,
                    _ => SubtitleAiRunStatusDto::Failed,
                })
            );
            match error {
                Some(word) => {
                    assert!(json.contains(&format!("\"error\":\"{word}\"")), "{json}");
                }
                None => assert_eq!(state.run.as_ref().and_then(|run| run.error), None),
            }
        }

        let battery = page_state(
            None,
            &ready_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            true,
        );
        assert_eq!(
            battery.run.as_ref().and_then(|run| run.error),
            Some(SubtitleAiRunErrorDto::Battery)
        );
        assert!(json_of(&battery).contains("\"error\":\"battery\""));

        let checking = page_state(None, &[], space(), Card::Nvidia, "zh", folder, false);
        assert_eq!(checking.parts.status, SubtitleAiPartsStatusDto::Checking);
        assert!(json_of(&checking).contains("\"status\":\"checking\""));

        let ready = page_state(
            None,
            &ready_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        assert_eq!(ready.parts.status, SubtitleAiPartsStatusDto::Ready);
        assert!(json_of(&ready).contains("\"status\":\"ready\""));

        let missing_parts: Vec<_> = PARTS
            .iter()
            .filter(|part| part.needed_by(Card::Nvidia) || part.id.same_job(PartId::WhisperLargeV3))
            .map(|part| PartStatus {
                id: part.id,
                state: PartState::Missing,
            })
            .collect();
        let missing = page_state(
            None,
            &missing_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        assert_eq!(missing.parts.status, SubtitleAiPartsStatusDto::Missing);
        assert!(json_of(&missing).contains("\"status\":\"missing\""));

        let mut downloading_parts = missing_parts.clone();
        downloading_parts[0].state = PartState::Downloading(Progress {
            done: 10,
            total: 100,
        });
        let downloading = page_state(
            None,
            &downloading_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        assert_eq!(
            downloading.parts.status,
            SubtitleAiPartsStatusDto::Downloading
        );
        assert!(json_of(&downloading).contains("\"status\":\"downloading\""));

        let turbo = PARTS
            .iter()
            .find(|part| part.id == PartId::WhisperLargeV3Turbo)
            .expect("turbo");
        let mut turbo_ready = missing_parts.clone();
        for status in &mut turbo_ready {
            if status.id == PartId::WhisperLargeV3Turbo {
                status.state = PartState::Ready(PartPlace::Own);
            } else if status.id == PartId::HyMt3 {
                status.state = PartState::Downloading(Progress {
                    done: 10,
                    total: 100,
                });
            }
        }
        let with_turbo = page_state(
            None,
            &turbo_ready,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        assert_eq!(
            with_turbo.parts.status,
            SubtitleAiPartsStatusDto::Downloading
        );
        assert!(with_turbo.parts.done_bytes >= turbo.size_bytes);

        for (error, word, dto) in [
            (
                DomainError::NetworkFailed,
                "network",
                SubtitleAiPartsErrorDto::Network,
            ),
            (
                DomainError::DriveSpaceFull,
                "space",
                SubtitleAiPartsErrorDto::Space,
            ),
            (
                DomainError::FileFailed,
                "hash",
                SubtitleAiPartsErrorDto::Hash,
            ),
            (
                DomainError::StorageFailed,
                "folder",
                SubtitleAiPartsErrorDto::Folder,
            ),
        ] {
            let mut failed_parts = missing_parts.clone();
            failed_parts[0].state = PartState::Failed(error);
            let failed = page_state(
                None,
                &failed_parts,
                space(),
                Card::Nvidia,
                "zh",
                folder,
                false,
            );
            assert_eq!(failed.parts.status, SubtitleAiPartsStatusDto::Failed);
            assert_eq!(failed.parts.error, Some(dto));
            let json = json_of(&failed);
            assert!(json.contains("\"status\":\"failed\""), "{json}");
            assert!(json.contains(&format!("\"error\":\"{word}\"")), "{json}");
        }

        let ids: Vec<_> = ready.parts.items.iter().map(|item| item.id).collect();
        assert_eq!(
            ids,
            [
                SubtitleAiPartIdDto::Listen,
                SubtitleAiPartIdDto::Translate,
                SubtitleAiPartIdDto::Engine
            ]
        );
        let json = json_of(&ready);
        for word in ["listen", "translate", "engine"] {
            assert!(json.contains(&format!("\"id\":\"{word}\"")), "{json}");
        }
        for key in [
            "totalBytes",
            "missingBytes",
            "doneBytes",
            "freeBytes",
            "nvidia",
        ] {
            assert!(json.contains(&format!("\"{key}\"")), "{json}");
        }
        let listening = snapshot(RunState::Listening, 100, 1);
        let with_run = page_state(
            Some(&listening),
            &ready_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        let run_json = json_of(&with_run);
        for key in [
            "runId",
            "sourceLang",
            "targetLang",
            "doneUntilMs",
            "fileName",
        ] {
            assert!(run_json.contains(&format!("\"{key}\"")), "{run_json}");
        }
    }

    #[test]
    fn sai_ipc_no_path_and_no_line_in_the_state() {
        let folder = "D:\\models\\MyPikPak-AI";
        let mut run = snapshot(RunState::Translating, 500, 4);
        run.key.account = "SENTINEL-ACCOUNT".into();
        run.key.entry = EntryId("SENTINEL-ENTRY".into());
        let mut parts = all_ready(Card::Nvidia);
        parts.push(PartStatus {
            id: PartId::HyMt3,
            state: PartState::Ready(PartPlace::Picked { listed: false }),
        });
        let state = page_state(
            Some(&run),
            &parts,
            space(),
            Card::Others,
            "zh",
            folder,
            false,
        );
        let json = json_of(&state);
        let value: serde_json::Value = serde_json::from_str(&json).expect("value");
        assert_eq!(state.parts.folder, folder);
        assert_eq!(value["parts"]["folder"].as_str(), Some(folder));
        assert!(!json.contains("SENTINEL"), "{json}");
        let mut without_folder = value.clone();
        without_folder["parts"]["folder"] = serde_json::Value::String(String::new());
        let stripped = without_folder.to_string();
        assert!(
            !stripped.contains('\\') && !stripped.contains('/'),
            "{stripped}"
        );
        assert_eq!(
            state.run.as_ref().and_then(|run| run.file_name.clone()),
            None
        );
        assert!(state.run.as_ref().is_some_and(|run| run.slow));
        let debug = format!("{state:?}");
        assert!(!debug.contains("SENTINEL"), "{debug}");
    }

    #[test]
    fn sai_ipc_a_finished_run_names_its_file() {
        let folder = "D:\\MyPikPak-AI";
        let ready_parts = all_ready(Card::Nvidia);
        let mut uploading = snapshot(RunState::Uploading, 4_000, 8);
        uploading.file_name = Some("Film.zh.srt".into());
        let during = page_state(
            Some(&uploading),
            &ready_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        assert_eq!(
            during.run.as_ref().and_then(|run| run.file_name.clone()),
            None
        );

        let mut done = snapshot(RunState::Done, 4_000, 8);
        done.file_name = Some("Film.zh.srt".into());
        let finished = page_state(
            Some(&done),
            &ready_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        assert_eq!(
            finished.run.as_ref().and_then(|run| run.file_name.clone()),
            Some("Film.zh.srt".into())
        );
    }

    #[test]
    fn sai_ipc_only_a_full_disk_says_space() {
        let folder = "D:\\MyPikPak-AI";
        let ready_parts = all_ready(Card::Nvidia);
        let full = snapshot(RunState::Failed(DomainError::DriveSpaceFull), 0, 0);
        let broken = snapshot(RunState::Failed(DomainError::StorageFailed), 0, 0);
        let space_state = page_state(
            Some(&full),
            &ready_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        let engine_state = page_state(
            Some(&broken),
            &ready_parts,
            space(),
            Card::Nvidia,
            "zh",
            folder,
            false,
        );
        assert_eq!(
            space_state.run.as_ref().and_then(|run| run.error),
            Some(SubtitleAiRunErrorDto::Space)
        );
        assert_eq!(
            engine_state.run.as_ref().and_then(|run| run.error),
            Some(SubtitleAiRunErrorDto::Engine)
        );
    }
}
