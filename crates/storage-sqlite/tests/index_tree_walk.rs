#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! SC-A6 subtree delete scope and SC-A7 recursive index join-order gate.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::search::{A, B, build, open, row as base_row};
use mypikpak_core::search::ports::{IndexPatch, IndexedEntry, SearchIndexStore};
use mypikpak_domain::drive::{EntryCategory, EntryKind};
use mypikpak_storage_sqlite::SqliteTransferStore;

fn entry(id: &str, parent: Option<&str>, folder: bool, name: &str) -> IndexedEntry {
    let mut entry = base_row(id, name, Some(10));
    entry.parent_id = parent.map(str::to_owned);
    entry.entry_kind = if folder {
        EntryKind::Folder
    } else {
        EntryKind::File
    };
    entry.category = if folder {
        EntryCategory::Folder
    } else {
        EntryCategory::Video
    };
    entry
}

fn subtree_entries() -> Vec<IndexedEntry> {
    vec![
        entry("del-root", None, true, "DeleteMe"),
        entry("del-l1", Some("del-root"), true, "DeleteLevel1"),
        entry(
            "del-l1-file",
            Some("del-root"),
            false,
            "delete-level1-file.mp4",
        ),
        entry("del-l2", Some("del-l1"), true, "DeleteLevel2"),
        entry(
            "del-l2-file",
            Some("del-l2"),
            false,
            "delete-level2-file.mp4",
        ),
        entry("del-l3", Some("del-l2"), true, "DeleteLevel3"),
        entry(
            "del-l3-file",
            Some("del-l3"),
            false,
            "delete-level3-file.mp4",
        ),
    ]
}

fn cycle_entries() -> Vec<IndexedEntry> {
    vec![
        entry("cyc-a", Some("cyc-b"), true, "CycleA"),
        entry("cyc-b", Some("cyc-a"), true, "CycleB"),
        entry("cyc-file", Some("cyc-a"), false, "cycle-file.mp4"),
    ]
}

fn search_ids(
    store: &SqliteTransferStore,
    account: &str,
    generation: i64,
    keyword: &str,
) -> Vec<String> {
    store
        .query_page(account, generation, keyword, None, None, 100)
        .unwrap()
        .into_iter()
        .map(|row| row.entry_id)
        .collect()
}

/// SC-A6: a synced delete removes the nested subtree and a parent cycle of the
/// active generation only; a sibling folder, the same ids in a building
/// generation and the same ids in another account stay, and the name search
/// no longer finds the deleted rows.
#[test]
fn sc_a6_delete_removes_exactly_the_subtree() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);

    let mut a_entries = subtree_entries();
    a_entries.extend(cycle_entries());
    a_entries.extend([
        entry("keep-root", None, true, "KeepRoot"),
        entry("sibling", None, true, "SiblingDir"),
        entry("sibling-file", Some("sibling"), false, "sibling-file.mp4"),
    ]);
    let g_a = build(&store, A, &a_entries);

    let mut b_entries = subtree_entries();
    b_entries.extend(cycle_entries());
    let g_b = build(&store, B, &b_entries);

    let g_a2 = store.begin_generation(A, 5).unwrap();
    store.insert_batch(A, g_a2, &subtree_entries()).unwrap();

    let outcome = store
        .apply_active_patches(
            A,
            &[
                IndexPatch::Delete("del-root".into()),
                IndexPatch::Delete("cyc-a".into()),
            ],
            None,
        )
        .unwrap();
    assert!(outcome.applied);
    assert_eq!(
        outcome.removed_rows, 10,
        "seven subtree rows and three cycle rows"
    );

    for keyword in [
        "deleteme",
        "deletelevel1",
        "delete-level1-file",
        "deletelevel2",
        "deletelevel3",
        "delete-level3-file",
        "cyclea",
        "cycleb",
        "cycle-file",
    ] {
        assert!(
            search_ids(&store, A, g_a, keyword).is_empty(),
            "deleted row still found by {keyword}"
        );
    }
    assert_eq!(search_ids(&store, A, g_a, "keeproot"), ["keep-root"]);
    assert_eq!(search_ids(&store, A, g_a, "siblingdir"), ["sibling"]);
    assert_eq!(search_ids(&store, A, g_a, "sibling-file"), ["sibling-file"]);

    let mut generation_two = search_ids(&store, A, g_a2, "delete");
    generation_two.sort();
    assert_eq!(
        generation_two,
        [
            "del-l1",
            "del-l1-file",
            "del-l2",
            "del-l2-file",
            "del-l3",
            "del-l3-file",
            "del-root",
        ]
    );

    let other_account = search_ids(&store, B, g_b, "delete");
    assert_eq!(other_account.len(), 7);
    let mut other_cycle = search_ids(&store, B, g_b, "cycle");
    other_cycle.sort();
    assert_eq!(other_cycle, ["cyc-a", "cyc-b", "cyc-file"]);
}

struct SqlLiteral {
    start_line: usize,
    text: String,
}

struct Finding {
    line: usize,
    message: String,
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

fn char_literal_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut j = at + 1;
    if j >= bytes.len() {
        return None;
    }
    if bytes[j] == b'\\' {
        j += 1;
        if j >= bytes.len() {
            return None;
        }
        if bytes[j] == b'u' && j + 1 < bytes.len() && bytes[j + 1] == b'{' {
            j += 2;
            while j < bytes.len() && bytes[j] != b'}' {
                j += 1;
            }
            j += 1;
        } else if bytes[j] == b'x' {
            j += 3;
        } else if bytes[j] != b'\n' {
            j += utf8_len(bytes[j]);
        } else {
            return None;
        }
    } else {
        j += utf8_len(bytes[j]);
    }
    (j < bytes.len() && bytes[j] == b'\'').then_some(j + 1)
}

fn unescape_string_literal(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'n' => {
                    out.push('\n');
                    i += 2;
                }
                b't' => {
                    out.push('\t');
                    i += 2;
                }
                b'r' => {
                    out.push('\r');
                    i += 2;
                }
                b'0' => {
                    out.push('\0');
                    i += 2;
                }
                b'\n' => i += 2,
                _ => {
                    let len = utf8_len(bytes[i + 1]).min(bytes.len() - i - 1);
                    out.push_str(&String::from_utf8_lossy(&bytes[i + 1..i + 1 + len]));
                    i += 1 + len;
                }
            }
            continue;
        }
        let len = utf8_len(bytes[i]).min(bytes.len() - i);
        out.push_str(&String::from_utf8_lossy(&bytes[i..i + len]));
        i += len;
    }
    out
}

fn sql_literals(source: &str) -> Vec<SqlLiteral> {
    let bytes = source.as_bytes();
    let mut literals = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if byte == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if byte == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            i += 2;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            continue;
        }
        if byte == b'\'' {
            if let Some(end) = char_literal_end(bytes, i) {
                i = end;
            } else {
                i += 1;
            }
            continue;
        }
        let raw_at = if byte == b'r' && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            Some(i)
        } else if (byte == b'b' || byte == b'c')
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'r'
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
        {
            Some(i + 1)
        } else {
            None
        };
        if let Some(raw) = raw_at {
            let mut j = raw + 1;
            let mut hashes = 0usize;
            while j < bytes.len() && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'"' {
                let start_line = line;
                let content_start = j + 1;
                let mut k = content_start;
                let mut closed = None;
                while k < bytes.len() {
                    if bytes[k] == b'"' {
                        let mut close = 0usize;
                        let mut m = k + 1;
                        while m < bytes.len() && bytes[m] == b'#' && close < hashes {
                            close += 1;
                            m += 1;
                        }
                        if close == hashes {
                            closed = Some((k, m));
                            break;
                        }
                    }
                    if bytes[k] == b'\n' {
                        line += 1;
                    }
                    k += 1;
                }
                if let Some((content_end, after)) = closed {
                    let text = &source[content_start..content_end];
                    if text.contains("WITH RECURSIVE") {
                        literals.push(SqlLiteral {
                            start_line,
                            text: text.to_owned(),
                        });
                    }
                    i = after;
                    continue;
                }
                i = bytes.len();
                continue;
            }
        }
        if byte == b'"' {
            let start_line = line;
            let content_start = i + 1;
            let mut j = content_start;
            let mut closed = None;
            while j < bytes.len() {
                if bytes[j] == b'"' {
                    closed = Some(j);
                    break;
                }
                if bytes[j] == b'\\' && j + 1 < bytes.len() {
                    if bytes[j + 1] == b'\n' {
                        line += 1;
                    }
                    j += 2;
                    continue;
                }
                if bytes[j] == b'\n' {
                    line += 1;
                }
                j += 1;
            }
            if let Some(content_end) = closed {
                let text = unescape_string_literal(&bytes[content_start..content_end]);
                if text.contains("WITH RECURSIVE") {
                    literals.push(SqlLiteral { start_line, text });
                }
                i = content_end + 1;
                continue;
            }
            i = bytes.len();
            continue;
        }
        i += 1;
    }
    literals
}

fn sql_tokens(sql: &str) -> Vec<(usize, String)> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if byte == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if byte == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            let start = i;
            let quote = byte;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if quote == b'\'' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            if quote == b'"' {
                tokens.push((start, sql[start..i].to_ascii_lowercase()));
            }
            continue;
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            tokens.push((start, sql[start..i].to_ascii_lowercase()));
            continue;
        }
        if byte.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                i += 1;
            }
            tokens.push((start, sql[start..i].to_ascii_lowercase()));
            continue;
        }
        if byte == b'?' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            tokens.push((start, sql[start..i].to_owned()));
            continue;
        }
        let start = i;
        i += 1;
        tokens.push((start, (byte as char).to_string()));
    }
    tokens
}

const SEARCH_TABLE: &str = "search_index_entries";

fn is_sql_keyword(token: &str) -> bool {
    matches!(
        token,
        "all"
            | "and"
            | "as"
            | "asc"
            | "by"
            | "case"
            | "cross"
            | "delete"
            | "desc"
            | "distinct"
            | "else"
            | "end"
            | "exists"
            | "from"
            | "full"
            | "group"
            | "having"
            | "in"
            | "indexed"
            | "inner"
            | "insert"
            | "into"
            | "is"
            | "join"
            | "left"
            | "limit"
            | "natural"
            | "not"
            | "null"
            | "offset"
            | "on"
            | "or"
            | "order"
            | "outer"
            | "recursive"
            | "right"
            | "select"
            | "set"
            | "then"
            | "union"
            | "update"
            | "using"
            | "values"
            | "when"
            | "where"
            | "with"
    )
}

fn is_identifier(token: &str) -> bool {
    let mut chars = token.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn search_aliases(tokens: &[(usize, String)]) -> Vec<String> {
    let mut aliases = Vec::new();
    for (index, (_, token)) in tokens.iter().enumerate() {
        if token != SEARCH_TABLE {
            continue;
        }
        let alias = match tokens.get(index + 1).map(|(_, token)| token.as_str()) {
            Some("as") => tokens.get(index + 2).map(|(_, token)| token.clone()),
            Some(next) if is_identifier(next) && !is_sql_keyword(next) => Some(next.to_owned()),
            _ => None,
        };
        aliases.push(alias.unwrap_or_else(|| SEARCH_TABLE.to_owned()));
    }
    aliases.sort();
    aliases.dedup();
    aliases
}

fn is_other_table_column(token: &str, aliases: &[String], alias: &str) -> bool {
    is_identifier(token)
        && !is_sql_keyword(token)
        && token != alias
        && !aliases.iter().any(|known| known == token)
}

fn parent_join_offset(
    tokens: &[(usize, String)],
    aliases: &[String],
    alias: &str,
) -> Option<usize> {
    for index in 2..tokens.len() {
        if tokens[index].1 != "parent_id" {
            continue;
        }
        if tokens[index - 1].1 != "." || tokens[index - 2].1 != alias {
            continue;
        }
        let forward = index + 4 < tokens.len()
            && matches!(tokens[index + 1].1.as_str(), "=" | "is")
            && tokens[index + 3].1 == "."
            && is_other_table_column(&tokens[index + 2].1, aliases, alias)
            && is_identifier(&tokens[index + 4].1)
            && !is_sql_keyword(&tokens[index + 4].1);
        if forward {
            return Some(tokens[index - 2].0);
        }
        let reverse = index >= 6
            && matches!(tokens[index - 3].1.as_str(), "=" | "is")
            && tokens[index - 5].1 == "."
            && is_other_table_column(&tokens[index - 6].1, aliases, alias)
            && is_identifier(&tokens[index - 4].1)
            && !is_sql_keyword(&tokens[index - 4].1);
        if reverse {
            return Some(tokens[index - 2].0);
        }
    }
    None
}

fn has_cross_join(sql: &str) -> bool {
    let normalized = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    normalized
        .to_ascii_lowercase()
        .contains("cross join search_index_entries")
}

/// SC-A7: returns (statements with such a comparison, findings) for `source`.
/// A statement fails when a `search_index_entries` alias compares its
/// `parent_id` with a column of another table (on either side of `=` or `IS`)
/// and the text lacks `CROSS JOIN search_index_entries`.
fn check_recursive_parent_joins(source: &str) -> (usize, Vec<Finding>) {
    let mut checked = 0usize;
    let mut findings = Vec::new();
    for literal in sql_literals(source) {
        let tokens = sql_tokens(&literal.text);
        let aliases = search_aliases(&tokens);
        if aliases.is_empty() {
            continue;
        }
        let mut reported = Vec::new();
        for alias in &aliases {
            if let Some(offset) = parent_join_offset(&tokens, &aliases, alias) {
                reported.push((offset, alias.clone()));
            }
        }
        reported.sort();
        reported.dedup();
        checked += usize::from(!reported.is_empty());
        if has_cross_join(&literal.text) {
            continue;
        }
        for (offset, alias) in reported {
            let line = literal.start_line + literal.text[..offset].matches('\n').count();
            findings.push(Finding {
                line,
                message: format!(
                    "WITH RECURSIVE statement compares {alias}.parent_id with another table without CROSS JOIN search_index_entries"
                ),
            });
        }
    }
    (checked, findings)
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// SC-A7 gate: every recursive query over `search_index_entries` in
/// `crates/storage-sqlite/src` that joins on `parent_id` pins the join order.
#[test]
fn sc_a7_recursive_index_queries_pin_the_join_order() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut checked = 0usize;
    let mut findings = Vec::new();
    for file in rust_files(&src) {
        let source = fs::read_to_string(&file).unwrap();
        let (count, file_findings) = check_recursive_parent_joins(&source);
        checked += count;
        let relative = file
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        for finding in file_findings {
            findings.push(format!(
                "src/{relative}:{}: {}",
                finding.line, finding.message
            ));
        }
    }
    assert!(
        findings.is_empty(),
        "SC-A7 recursive index queries must pin the join order:\n{}",
        findings.join("\n")
    );
    assert!(
        checked >= 5,
        "expected at least five recursive parent_id joins, checked {checked}"
    );
}

#[test]
fn sc_a7_check_flags_bad_samples_and_passes_good_ones() {
    let bad_forward = r##"fn bad() {
    let sql = r#"WITH RECURSIVE tree(id) AS (
        SELECT ?1
        UNION
        SELECT c.entry_id FROM search_index_entries c INDEXED BY idx_search_entries_parent
        JOIN tree t ON c.parent_id = t.id
        WHERE c.account_scope = ?1 AND c.generation = ?2
    ) SELECT id FROM tree"#;
}
"##;
    let (checked, findings) = check_recursive_parent_joins(bad_forward);
    assert_eq!(checked, 1);
    assert_eq!(findings.len(), 1, "{:?}", findings.len());
    assert_eq!(findings[0].line, 6);
    assert!(findings[0].message.contains("c.parent_id"));

    let bad_reverse = "fn bad() {\n    let sql = \"WITH RECURSIVE tree(id) AS (\n        SELECT ?1\n        UNION\n        SELECT c.entry_id FROM search_index_entries c\n        WHERE t.id = c.parent_id\n    ) SELECT id FROM tree\";\n}\n";
    let (checked, findings) = check_recursive_parent_joins(bad_reverse);
    assert_eq!(checked, 1);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].line, 6);
    assert!(findings[0].message.contains("c.parent_id"));

    let good = r##"fn good() {
    let pinned = r#"WITH RECURSIVE tree(id) AS (
        SELECT ?1
        UNION
        SELECT c.entry_id FROM tree t CROSS JOIN search_index_entries c INDEXED BY idx_search_entries_parent
        WHERE c.account_scope = ?1 AND c.generation = ?2 AND t.id = c.parent_id
    ) SELECT id FROM tree"#;
    let measures = r#"WITH RECURSIVE sampled(row_bytes) AS (
        SELECT LENGTH(CAST(e.parent_id AS BLOB)) FROM search_index_entries e
    ) SELECT AVG(row_bytes) FROM sampled"#;
    let collections = r#"WITH RECURSIVE subtree(id) AS (
        SELECT collection_id FROM local_collections WHERE account_scope = ?1 AND collection_id = ?2
        UNION
        SELECT c.collection_id FROM local_collections c JOIN subtree s ON c.parent_id = s.id
        WHERE c.account_scope = ?1
    ) SELECT id FROM subtree"#;
}
"##;
    let (checked, findings) = check_recursive_parent_joins(good);
    assert_eq!(checked, 1, "only the pinned statement joins the index");
    assert!(findings.is_empty(), "{:?}", findings.len());
}
