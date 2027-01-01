//! Gates of the command line: the fixed list of requests (CLI-R7), no window in
//! its wiring (CLI-R4), one place that writes to the terminal (CLI-R10).

use super::{is_cfg_test, item_attrs, sources};
use syn::visit::{self, Visit};

const REQUESTS: &str = "crates/domain/src/control/request.rs";
const CONTROL_WIRING: &str = "crates/desktop/src/wiring/control/";
const CLIENT: &str = "crates/cli/src/";
const CLIENT_OUTPUT: &str = "crates/cli/src/output/";

/// Every type a request is made of. A new command, field or type comes in here
/// only with a rule in `docs/plans/headless-cli.md`; permanent delete, emptying
/// the trash and taking back a share need the user's words (CLI-R7).
const FIXED_LIST: &[&str] = &[
    "ControlSecret(String)",
    "ClientHello{protocol, client_version}",
    "ClientFrame::Hello(ClientHello)",
    "ClientFrame::Request(ControlRequest)",
    "ControlWrite{request_id, dry_run}",
    "ControlWait::Queued",
    "ControlWait::Done",
    "ControlWait::Follow",
    "OnConflict::Skip",
    "OnConflict::KeepBoth",
    "OnConflict::Fail",
    "TransferSelection::All",
    "TransferSelection::Ids(Vec)",
    "FindSort::Size",
    "FindSort::Date",
    "FindSort::Name",
    "RenamePair{item, name}",
    "ControlRequest::AppStatus",
    "ControlRequest::Quota",
    "ControlRequest::Ls{folder, limit}",
    "ControlRequest::Info{item}",
    "ControlRequest::Search{text, filter, limit}",
    "ControlRequest::Mkdir{write, path, parents}",
    "ControlRequest::Mv{write, items, folder}",
    "ControlRequest::Cp{write, items, folder}",
    "ControlRequest::Rename{write, item, name}",
    "ControlRequest::Rm{write, items, confirmed}",
    "ControlRequest::TrashList{limit}",
    "ControlRequest::TrashRestore{write, ids}",
    "ControlRequest::Upload{write, local_paths, folder, on_conflict, wait}",
    "ControlRequest::Download{write, items, local_folder, wait}",
    "ControlRequest::TransfersList{state, limit}",
    "ControlRequest::TransfersPause{write, transfers}",
    "ControlRequest::TransfersResume{write, transfers}",
    "ControlRequest::TransfersCancel{write, transfers, confirmed}",
    "ControlRequest::Add{write, links, folder, wait}",
    "ControlRequest::TasksList{state, limit}",
    "ControlRequest::Find{folder, name, filter, larger, smaller, older, newer, sort, limit}",
    "ControlRequest::RenameMany{write, pairs}",
    "ControlRequest::Star{write, items, starred}",
    "ControlRequest::Duplicates{folder, larger, verify, limit}",
    "ControlRequest::ArchiveList{archive, inner, password, limit}",
    "ControlRequest::ArchiveStatus{operation}",
    "ControlRequest::Unpack{write, archive, folder, inner, password, wait}",
    "ControlRequest::HistoryList{limit}",
    "ControlRequest::LibraryRoots",
    "ControlRequest::LibraryRootAdd{write, folders}",
    "ControlRequest::LibraryRootRemove{write, folder, confirmed}",
    "ControlRequest::LibraryWorks{text, actor, tag, director, series, studio, label, state, subtitle, sort, limit}",
    "ControlRequest::LibraryInfo{work}",
    "ControlRequest::LibraryNames{kind, text, limit}",
    "ControlRequest::LibraryTag{write, works, add, remove}",
    "ControlRequest::LibraryTagRename{write, tag, name, confirmed}",
    "ControlRequest::LibraryCode{write, work, code}",
    "ControlRequest::LibrarySync{write}",
    "ControlRequest::ScrapePreview{write, works, wait}",
    "ControlRequest::ScrapeResults{job, limit}",
    "ControlRequest::ScrapeChoose{write, job, work, candidate}",
    "ControlRequest::ScrapeApply{write, job, works, overwrite_cover, subtitles, confirmed, wait}",
    "ControlRequest::OrganizePlan{write, works, folder, all_together}",
    "ControlRequest::OrganizeRun{write, plan, rows, confirmed, wait}",
    "ControlRequest::OrganizeStatus",
    "ControlRequest::OrganizeStop{write}",
    "ControlRequest::OrganizeResume{write}",
    "ControlRequest::OrganizeUndo{write, confirmed, wait}",
    "ControlRequest::CollectionsList",
    "ControlRequest::CollectionItems{collection, below, limit}",
    "ControlRequest::CollectionCreate{write, name, parent}",
    "ControlRequest::CollectionRename{write, collection, name}",
    "ControlRequest::CollectionMove{write, collection, parent}",
    "ControlRequest::CollectionAdd{write, collection, items}",
    "ControlRequest::CollectionRemove{write, collection, items}",
    "ControlRequest::SharesList{limit}",
    "ControlRequest::ShareInfo{share}",
    "ControlRequest::ShareCreate{write, items, days, until, password, confirmed}",
    "ControlRequest::ShareView{link, passcode, folder, limit}",
    "ControlRequest::ShareSave{write, link, passcode, ids, folder}",
    "ControlRequest::Subtitle{write, video, to_lang, from_lang, wait}",
];

fn fields(fields: &syn::Fields) -> String {
    let names: Vec<String> = fields
        .iter()
        .map(|field| match (&field.ident, &field.ty) {
            (Some(name), _) => name.to_string(),
            (None, syn::Type::Path(ty)) => super::last_segment(&super::segments(&ty.path)),
            (None, _) => "?".to_owned(),
        })
        .collect();
    match fields {
        syn::Fields::Named(_) => format!("{{{}}}", names.join(", ")),
        syn::Fields::Unnamed(_) => format!("({})", names.join(", ")),
        syn::Fields::Unit => String::new(),
    }
}

/// The types of the file as they stand in `FIXED_LIST`. An item that is neither
/// a type nor an import is listed too, so nothing can be added unseen.
fn request_types(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for item in syn::parse_file(source).unwrap().items {
        if item_attrs(&item).iter().any(is_cfg_test) {
            continue;
        }
        match item {
            syn::Item::Use(_) => {}
            syn::Item::Impl(item)
                if matches!(&*item.self_ty, syn::Type::Path(path) if path.path.is_ident("ControlSecret"))
                    && item.trait_.as_ref().is_some_and(|(_, path, _)| {
                        path.segments
                            .last()
                            .is_some_and(|segment| segment.ident == "Debug")
                    }) => {}
            syn::Item::Struct(item) => {
                found.push(format!("{}{}", item.ident, fields(&item.fields)));
            }
            syn::Item::Enum(item) => found.extend(item.variants.iter().map(|variant| {
                format!(
                    "{}::{}{}",
                    item.ident,
                    variant.ident,
                    fields(&variant.fields)
                )
            })),
            _ => found.push("an item that is no type".to_owned()),
        }
    }
    found
}

#[test]
fn cli_r7_requests_are_the_fixed_list() {
    let (_, source) = sources()
        .iter()
        .find(|(path, _)| path == REQUESTS)
        .expect("the requests stand in one file");
    assert_eq!(request_types(source), FIXED_LIST);
}

#[test]
fn cli_r7_a_new_request_or_flag_changes_the_list() {
    let list = |source| request_types(source).join("; ");
    assert_eq!(
        list("enum ControlRequest { Rm { items: Vec<String> }, EmptyTrash }"),
        "ControlRequest::Rm{items}; ControlRequest::EmptyTrash"
    );
    assert_eq!(
        list("struct ControlWrite { request_id: String, permanent: bool }"),
        "ControlWrite{request_id, permanent}"
    );
    assert_eq!(list("type Hidden = Other;"), "an item that is no type");
}

/// Uses of these names outside of tests, macros included.
fn uses_of(names: &[&str], path: &str, source: &str) -> Vec<String> {
    struct Uses<'a> {
        names: &'a [&'a str],
        found: Vec<String>,
    }
    impl<'ast> Visit<'ast> for Uses<'_> {
        fn visit_item(&mut self, item: &'ast syn::Item) {
            if !item_attrs(item).iter().any(is_cfg_test) {
                visit::visit_item(self, item);
            }
        }
        fn visit_ident(&mut self, name: &'ast syn::Ident) {
            if self.names.iter().any(|wanted| name == wanted) {
                self.found.push(name.to_string());
            }
        }
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            self.found.extend(
                super::macro_words(mac)
                    .into_iter()
                    .filter(|word| self.names.contains(&word.as_str())),
            );
            visit::visit_macro(self, mac);
        }
    }
    let mut uses = Uses {
        names,
        found: Vec::new(),
    };
    if let Some(ast) = super::parse_non_test(path, source) {
        uses.visit_file(&ast);
    }
    uses.found
}

fn window_names(path: &str, source: &str) -> Vec<String> {
    if !path.starts_with(CONTROL_WIRING) {
        return Vec::new();
    }
    uses_of(
        &["WebviewWindow", "WebviewWindowBuilder", "WindowBuilder"],
        path,
        source,
    )
}

fn terminal_names(path: &str, source: &str) -> Vec<String> {
    if !path.starts_with(CLIENT) || path.starts_with(CLIENT_OUTPUT) {
        return Vec::new();
    }
    uses_of(&["stdout", "stderr", "Stdout", "Stderr"], path, source)
}

#[test]
fn cli_r4_the_control_wiring_names_no_window() {
    for (path, source) in sources() {
        let found = window_names(path, source);
        assert!(found.is_empty(), "CLI-R4: {path} names {found:?}");
    }
    let path = "crates/desktop/src/wiring/control/drive.rs";
    for source in [
        "fn f(window: tauri::WebviewWindow) {}",
        "use tauri::{Manager, WebviewWindowBuilder as Builder};",
    ] {
        assert_eq!(window_names(path, source).len(), 1, "{source}");
    }
}

#[test]
fn cli_r10_only_the_output_folder_writes_to_the_terminal() {
    for (path, source) in sources() {
        let found = terminal_names(path, source);
        assert!(found.is_empty(), "CLI-R10: {path} names {found:?}");
    }
    let path = "crates/cli/src/run.rs";
    for source in [
        "fn f() { let _ = std::io::stdout().write_all(b\"x\"); }",
        "use std::io::stderr as other;",
        "fn f() { let _ = writeln!(std::io::stdout(), \"x\"); }",
    ] {
        assert_eq!(terminal_names(path, source).len(), 1, "{source}");
    }
}
