//! CLI-R18 `duplicates` command and keep-rule evaluation.

use std::collections::{HashMap, HashSet};

use mypikpak_core::drive::resolve::ResolvedPath;
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRow, DuplicateRow,
        EntryRow,
    },
    drive::{EntryCategory, EntryId},
    duplicates::{
        DuplicateEntry, DuplicateFolder, DuplicateQuery, DuplicateScope, KeepRule, KeepRuleKind,
    },
    limits::CONTROL_LIST_DEFAULT_ROWS,
    time::format_rfc3339_utc_ms,
};

use super::ExtrasContext;
use crate::wiring::control::{
    areas::Call,
    errors::to_control_error,
    read::{EventSink, emit_rows_in_chunks, resolve_error_to_control},
};

// reuse-ignore: CLI control handler/adapter for run_duplicates; distinct from run
pub(super) async fn run_duplicates(
    ctx: &dyn ExtrasContext,
    call: &Call<'_>,
    folder: Option<&str>,
    larger: Option<u64>,
    verify: bool,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let scope = match folder {
        Some(address) => match ctx.resolve_for_read(call.session_id, address).await {
            Ok(ResolvedPath::Root) => DuplicateScope::All,
            // B9: a folder counts with everything below it.
            Ok(ResolvedPath::Entry(entry)) => DuplicateScope::Folder {
                id: entry.id,
                recursive: true,
            },
            Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
        },
        None => DuplicateScope::All,
    };

    let query = DuplicateQuery {
        scope,
        categories: Vec::new(),
        // B9: missing `larger` uses the default of the page (1 MiB).
        min_size_bytes: larger.unwrap_or(DuplicateQuery::DEFAULT_MIN_SIZE_BYTES),
    };

    let result = match ctx.find_duplicates(call.session_id, "cli", query).await {
        Ok(result) => result,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };

    // B5: no index returns the same error as `search` without starting a build.
    if result.generation.is_none() {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Failed,
                "The search index has not been built yet.",
                "Open MyPikPak to build the search index.",
            )),
            0,
        );
    }

    let rules = match ctx.duplicate_keep_rules(call.session_id).await {
        Ok(rules) => rules,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };

    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let more = result.groups.len() > cap;
    let shown_groups: Vec<_> = result.groups.into_iter().take(cap).collect();

    // Ruling 4: verify asks the cloud for at most the groups that are shown.
    let verified_map: HashMap<String, bool> = if verify {
        let entry_ids: Vec<EntryId> = shown_groups
            .iter()
            .flat_map(|group| group.entries.iter().map(|entry| entry.id.clone()))
            .collect();
        if entry_ids.is_empty() {
            HashMap::new()
        } else {
            match ctx.verify_duplicates(call.session_id, entry_ids).await {
                Ok(checks) => checks
                    .into_iter()
                    .map(|check| {
                        (
                            check.entry_id.0,
                            check.exists && !check.trashed && !check.unverified,
                        )
                    })
                    .collect(),
                Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
            }
        }
    } else {
        HashMap::new()
    };

    let folder_ctx = FolderContext::build(&result.folders);
    let mut rows = Vec::new();
    for (idx, group) in shown_groups.into_iter().enumerate() {
        let group_number = u32::try_from(idx + 1).unwrap_or(u32::MAX);
        let keep_ids = select_keep_ids(&group.entries, &rules, &folder_ctx);
        let size_bytes = group.size_bytes;
        for entry in group.entries {
            let keep = keep_ids.contains(&entry.id.0);
            let verified = verify.then(|| verified_map.get(&entry.id.0).copied().unwrap_or(false));
            let path = if entry.parent_path.is_empty() || entry.parent_path == "/" {
                format!("/{}", entry.name)
            } else {
                crate::wiring::control::paths::label_child_path(&entry.parent_path, &entry.name)
            };
            rows.push(ControlRow::Duplicate(DuplicateRow {
                group: group_number,
                keep,
                verified,
                entry: EntryRow {
                    id: Some(entry.id.0),
                    name: entry.name,
                    category: EntryCategory::Other,
                    path: Some(path),
                    size_bytes: Some(size_bytes),
                    modified_at: entry.modified_at_ms.map(format_rfc3339_utc_ms),
                    purge_at: None,
                    old_path: None,
                    starred: Some(entry.starred),
                },
            }));
        }
    }

    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

// Keep rules evaluation mirroring `ui/src/domain/keepRules.ts` and `keepPolicy.ts`.

struct FolderContext {
    folders: HashMap<String, DuplicateFolder>,
    chains: HashMap<String, Vec<String>>,
    depths: HashMap<String, usize>,
}

impl FolderContext {
    fn build(folders: &[DuplicateFolder]) -> Self {
        let by_id: HashMap<String, DuplicateFolder> = folders
            .iter()
            .map(|folder| (folder.id.0.clone(), folder.clone()))
            .collect();
        let mut chains = HashMap::new();
        let mut depths = HashMap::new();
        for folder in folders {
            let mut active = HashSet::new();
            let chain = compute_chain(&folder.id.0, &by_id, &mut chains, &mut depths, &mut active);
            let _ = chain;
        }
        Self {
            folders: by_id,
            chains,
            depths,
        }
    }

    fn chain<'a>(&'a self, entry: &'a DuplicateEntry) -> Vec<&'a str> {
        let Some(parent_id) = entry.parent_id.as_ref() else {
            return Vec::new();
        };
        match self.chains.get(&parent_id.0) {
            Some(chain) => chain.iter().map(String::as_str).collect(),
            None => vec![parent_id.0.as_str()],
        }
    }

    fn depth(&self, entry: &DuplicateEntry) -> usize {
        let Some(parent_id) = entry.parent_id.as_ref() else {
            return 0;
        };
        self.depths.get(&parent_id.0).copied().unwrap_or(1)
    }

    fn in_folder(&self, entry: &DuplicateEntry, folder_id: &str) -> bool {
        entry.parent_id.is_some() && self.chain(entry).contains(&folder_id)
    }

    fn is_work(&self, entry: &DuplicateEntry) -> bool {
        self.chain(entry)
            .into_iter()
            .any(|id| self.folders.get(id).is_some_and(|folder| folder.is_work))
    }

    fn is_single(&self, entry: &DuplicateEntry) -> bool {
        entry
            .parent_id
            .as_ref()
            .and_then(|id| self.folders.get(&id.0))
            .is_some_and(|folder| folder.single_file)
    }
}

fn compute_chain(
    id: &str,
    by_id: &HashMap<String, DuplicateFolder>,
    chains: &mut HashMap<String, Vec<String>>,
    depths: &mut HashMap<String, usize>,
    active: &mut HashSet<String>,
) -> Vec<String> {
    if let Some(cached) = chains.get(id) {
        return cached.clone();
    }
    if !active.insert(id.to_owned()) {
        return vec![id.to_owned()];
    }
    let parent = by_id
        .get(id)
        .and_then(|folder| folder.parent_id.as_ref())
        .map(|pid| pid.0.clone());
    let mut chain = vec![id.to_owned()];
    if let Some(parent_id) = parent {
        for part in compute_chain(&parent_id, by_id, chains, depths, active) {
            if part != id {
                chain.push(part);
            }
        }
    }
    active.remove(id);
    depths.insert(id.to_owned(), chain.len());
    chains.insert(id.to_owned(), chain.clone());
    chain
}

fn is_clean_duplicate_name(name: &str) -> bool {
    if name.contains("副本") || name.to_ascii_lowercase().contains("copy") {
        return false;
    }
    let bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < bytes.len() && bytes[j] == b')' {
                return false;
            }
        }
        i += 1;
    }
    true
}

// reuse-ignore: CLI control handler/adapter for compare_oldest; distinct from compare_trash
fn compare_oldest(a: &DuplicateEntry, b: &DuplicateEntry) -> std::cmp::Ordering {
    match (a.created_at_ms, b.created_at_ms) {
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(left), Some(right)) if left != right => left.cmp(&right),
        _ => a.id.0.cmp(&b.id.0),
    }
}

// reuse-ignore: CLI control handler/adapter for compare_newest; distinct from compare_trash
fn compare_newest(a: &DuplicateEntry, b: &DuplicateEntry) -> std::cmp::Ordering {
    match (a.created_at_ms, b.created_at_ms) {
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(left), Some(right)) if left != right => right.cmp(&left),
        _ => a.id.0.cmp(&b.id.0),
    }
}

// reuse-ignore: CLI control handler/adapter for select_keep_ids; distinct from KeepRuleKind
fn select_keep_ids(
    entries: &[DuplicateEntry],
    rules: &[KeepRule],
    ctx: &FolderContext,
) -> HashSet<String> {
    if entries.len() <= 1 {
        return entries.iter().map(|entry| entry.id.0.clone()).collect();
    }
    let protected: Vec<&DuplicateEntry> = entries
        .iter()
        .filter(|entry| entry.starred || entry.in_collections > 0)
        .collect();
    if protected.len() >= 2 {
        return entries.iter().map(|entry| entry.id.0.clone()).collect();
    }
    if let [only] = protected.as_slice() {
        return HashSet::from([only.id.0.clone()]);
    }
    let mut candidates: Vec<&DuplicateEntry> = entries.iter().collect();
    for rule in rules {
        if candidates.len() <= 1 {
            break;
        }
        let folder_id = rule.folder.as_ref().map_or("", |f| f.id.0.as_str());
        match rule.kind {
            KeepRuleKind::KeepWork => {
                let matching: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|entry| ctx.is_work(entry))
                    .collect();
                if !matching.is_empty() && matching.len() < candidates.len() {
                    candidates = matching;
                }
            }
            KeepRuleKind::KeepFolder => {
                let matching: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|entry| ctx.in_folder(entry, folder_id))
                    .collect();
                if !matching.is_empty() && matching.len() < candidates.len() {
                    candidates = matching;
                }
            }
            KeepRuleKind::KeepDeepest => {
                let deepest = candidates.iter().map(|e| ctx.depth(e)).max().unwrap_or(0);
                let matching: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|entry| ctx.depth(entry) == deepest)
                    .collect();
                if !matching.is_empty() && matching.len() < candidates.len() {
                    candidates = matching;
                }
            }
            KeepRuleKind::KeepOldest => {
                if let Some(&winner) = candidates.iter().min_by(|a, b| compare_oldest(a, b)) {
                    candidates = vec![winner];
                }
            }
            KeepRuleKind::KeepNewest => {
                if let Some(&winner) = candidates.iter().min_by(|a, b| compare_newest(a, b)) {
                    candidates = vec![winner];
                }
            }
            KeepRuleKind::DeleteRoot => {
                let survivors: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|entry| entry.parent_id.is_some())
                    .collect();
                if !survivors.is_empty() && survivors.len() < candidates.len() {
                    candidates = survivors;
                }
            }
            KeepRuleKind::DeleteSingle => {
                let survivors: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|entry| !ctx.is_single(entry))
                    .collect();
                if !survivors.is_empty() && survivors.len() < candidates.len() {
                    candidates = survivors;
                }
            }
            KeepRuleKind::DeleteFolder => {
                let survivors: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|entry| !ctx.in_folder(entry, folder_id))
                    .collect();
                if !survivors.is_empty() && survivors.len() < candidates.len() {
                    candidates = survivors;
                }
            }
            KeepRuleKind::DeleteCopyName => {
                let survivors: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|entry| is_clean_duplicate_name(&entry.name))
                    .collect();
                if !survivors.is_empty() && survivors.len() < candidates.len() {
                    candidates = survivors;
                }
            }
        }
    }
    let kept = candidates
        .into_iter()
        .min_by(|a, b| compare_oldest(a, b))
        .unwrap_or(&entries[0]);
    HashSet::from([kept.id.0.clone()])
}
