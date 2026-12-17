#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_domain::drive::{EntryCategory, EntryKind};
use mypikpak_provider_pikpak::wire::{decode_entry, decode_file, decode_page, decode_row_entries};
use serde_json::json;

#[test]
fn numeric_tag_and_scalar_fields_never_fail_the_whole_page() {
    // P02 live: one row carried `tags:[{"name":0,"type":"STAR"}]`; the strict
    // Option<String> read rejected it and the entire 100-row page failed to
    // decode. Numbers/bools in string slots now stringify; non-array tags drop.
    let page = decode_page(&json!({
        "kind": "drive#fileList",
        "files": [
            {"id":"ok","name":"a","kind":"drive#file"},
            {"id":"num","name":"b","tags":[{"name":0,"type":"STAR"}]},
            {"id":"scalar","name":"c","tags":"none","starred":1,"trashed":0},
            {"id":"obj","name":"d","tags":{"type":"STAR"}}
        ],
        "next_page_token": ""
    }))
    .unwrap();
    let files = page.files.unwrap();
    assert_eq!(files.len(), 4);
    let starred = decode_entry(&files[1]).unwrap();
    assert!(starred.starred, "numeric-name STAR tag still marks starred");
    let scalar = decode_entry(&files[2]).unwrap();
    assert!(scalar.starred, "starred:1 reads as true");
    let obj = decode_entry(&files[3]).unwrap();
    assert!(!obj.starred, "non-array tags degrades to none");
}

#[test]
fn null_is_missing_for_every_optional_file_field_and_unknowns_are_ignored() {
    let file = decode_file(&json!({"id":"f","name":null,"tags":null,"trashed":null,"starred":null,"params":null,"kind":null,"folder_type":null,"unknown":"x"})).unwrap();
    let entry = decode_entry(&file).unwrap();
    assert_eq!(entry.name, "");
    assert_eq!(entry.kind, EntryKind::File);
    assert!(!entry.starred);
    let unknown = decode_entry(
        &decode_file(
            &json!({"id":"u","kind":"future#kind","phase":"FUTURE","tags":[{"type":"STAR"}]}),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(unknown.starred);
}

#[test]
fn folders_use_kind_only_and_extensions_cover_file_categories() {
    let folder = decode_entry(
        &decode_file(&json!({"id":"d","kind":"drive#folder","folder_type":""})).unwrap(),
    )
    .unwrap();
    assert_eq!(folder.category, EntryCategory::Folder);
    for (extension, category) in [
        ("mp4", EntryCategory::Video),
        ("mp3", EntryCategory::Audio),
        ("jpg", EntryCategory::Image),
        ("docx", EntryCategory::Doc),
        ("tgz", EntryCategory::Archive),
    ] {
        let entry = decode_entry(&decode_file(&json!({"id":extension,"file_extension":extension,"mime_type":"application/octet-stream","folder_type":""})).unwrap()).unwrap();
        assert_eq!(entry.category, category, "{extension}");
    }
    let archive =
        decode_entry(&decode_file(&json!({"id":"zip","mime_type":"application/zip"})).unwrap())
            .unwrap();
    assert_eq!(archive.category, EntryCategory::Archive);
    let fallback = decode_entry(
        &decode_file(
            &json!({"id":"fallback","mime_type":"application/custom","file_extension":"mp4"}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(fallback.category, EntryCategory::Video);
    let debug = format!(
        "{:?}",
        decode_file(
            &json!({"id":"secret-id","kind":"drive#file","params":{"token":"secret-token"}})
        )
        .unwrap()
    );
    assert!(
        debug.contains("secret-id")
            && debug.contains("drive#file")
            && !debug.contains("secret-token")
    );
}

#[test]
fn vnd_mime_families() {
    // PV1-19: only the office/opendocument/ms-* vnd families are documents;
    // every other application/vnd.* falls back to the extension.
    for mime in [
        "application/vnd.ms-excel",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "application/vnd.oasis.opendocument.presentation",
    ] {
        let entry =
            decode_entry(&decode_file(&json!({"id": "office", "mime_type": mime})).unwrap())
                .unwrap();
        assert_eq!(entry.category, EntryCategory::Doc, "{mime}");
    }
    let apk = decode_entry(
        &decode_file(
            &json!({"id":"apk","mime_type":"application/vnd.android.package-archive","file_extension":"apk"}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(apk.category, EntryCategory::Other);
    let rar = decode_entry(
        &decode_file(&json!({"id":"rar","mime_type":"application/vnd.rar","file_extension":"rar"}))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(rar.category, EntryCategory::Archive);
    for ext in [
        "heic", "heif", "avif", "tiff", "tif", "dng", "cr2", "cr3", "nef", "arw", "raf", "orf",
        "rw2", "psd", "jxl", "ico", "svg", "HEIC", "JPG",
    ] {
        let img = decode_entry(
            &decode_file(
                &json!({"id": ext, "mime_type": "application/octet-stream", "file_extension": ext}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(img.category, EntryCategory::Image, "{ext}");
    }
}

#[test]
fn r59_row_shape_table_accepts_every_shape_the_official_client_tolerates() {
    // R59-B-F3 root cause: a row whose `size` was a float, a negative number, a
    // bool or a non-numeric string failed the strict u64 read, which made
    // `decode_page` reject the entire response as drive_invalid_response. Every
    // shape below now decodes; only a missing id drops a row.
    let shapes = vec![
        json!({"id": "num", "name": "a.txt", "size": 1024}),
        json!({"id": "str", "name": "b.txt", "size": "1024"}),
        json!({"id": "float", "name": "c.txt", "size": 1024.0}),
        json!({"id": "exp", "name": "d.txt", "size": "1.0e3"}),
        json!({"id": "neg", "name": "e.txt", "size": -1}),
        json!({"id": "bool", "name": "f.txt", "size": true}),
        json!({"id": "null", "name": "g.txt", "size": null}),
        json!({"id": "noname", "size": 1}),
        json!({"id": "nullkind", "kind": null}),
        json!({"id": "futurekind", "kind": "drive#future", "phase": "FUTURE_TYPE_NEXT"}),
        json!({"id": "notime", "name": "h.txt"}),
        json!({"id": "numtime", "modified_time": 1_769_817_600}),
        json!({"id": "objparams", "params": "not-an-object"}),
        json!({"id": "strbool", "trashed": "false", "starred": "yes"}),
    ];
    let page = decode_page(&json!({"files": shapes.clone(), "next_page_token": "p2"})).unwrap();
    assert!(
        page.rejected_rows.is_empty(),
        "no shape reaches a row_field rejection"
    );
    let files = page.files.unwrap();
    assert_eq!(files.len(), shapes.len());
    let (entries, rejected) = decode_row_entries(&files, Vec::new());
    assert!(rejected.is_empty());
    assert_eq!(entries.len(), shapes.len());
    let field = |id: &str| {
        entries
            .iter()
            .find(|entry| entry.id.0 == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    assert_eq!(field("num").size_bytes, Some(1024));
    assert_eq!(field("str").size_bytes, Some(1024));
    assert_eq!(field("float").size_bytes, Some(1024));
    assert_eq!(field("exp").size_bytes, None);
    assert_eq!(field("neg").size_bytes, None);
    assert_eq!(field("bool").size_bytes, None);
    assert_eq!(field("noname").name, "");
    assert_eq!(field("nullkind").kind, EntryKind::File);
    assert_eq!(field("futurekind").category, EntryCategory::Other);
    assert_eq!(field("notime").modified_at, None);
    assert_eq!(field("numtime").modified_at.as_deref(), Some("1769817600"));
    assert!(
        !field("strbool").starred,
        "an unparsable bool degrades to false"
    );

    // The one unusable key: a row without an id cannot be opened or de-duplicated.
    let page = decode_page(&json!({"files": [
        {"name": "no-id.txt"},
        {"id": "   "},
        {"id": "ok", "name": "ok.txt"}
    ]}))
    .unwrap();
    let (entries, rejected) = decode_row_entries(&page.files.unwrap(), page.rejected_rows);
    assert_eq!(rejected, vec!["id", "id"]);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id.0, "ok");
}

#[test]
fn api_i44_extension_beats_mime_for_video_and_audio() {
    // API-I44 (official): exact extension match before any MIME rule.
    for (name, mime, category) in [
        ("clip.wmv", "application/octet-stream", EntryCategory::Video),
        ("clip.wmv", "application/vnd.ms-asf", EntryCategory::Video),
        ("old.asf", "application/octet-stream", EntryCategory::Video),
        (
            "real.rmvb",
            "application/octet-stream",
            EntryCategory::Video,
        ),
        ("hd.m2ts", "application/octet-stream", EntryCategory::Video),
        ("song.wma", "application/octet-stream", EntryCategory::Audio),
        (
            "movie.WMV",
            "application/octet-stream",
            EntryCategory::Video,
        ),
    ] {
        let entry = decode_entry(
            &decode_file(
                &json!({"id": name, "name": name, "kind":"drive#file", "mime_type": mime}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(entry.category, category, "{name} / {mime}");
    }
    // file_extension may include a leading dot; an empty one derives from name.
    let dotted = decode_entry(
        &decode_file(
            &json!({"id":"d","name":"clip","kind":"drive#file","mime_type":"application/octet-stream","file_extension":".WMV"}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(dotted.category, EntryCategory::Video);
    let derived = decode_entry(
        &decode_file(
            &json!({"id":"v","name":"movie.rmvb","kind":"drive#file","mime_type":"application/octet-stream","file_extension":""}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(derived.category, EntryCategory::Video);
}

#[test]
fn api_i44_non_media_names_keep_their_categories() {
    // video/webp_pipe never counts as video by MIME; the .webp name decodes as image.
    let webp_pipe = decode_entry(
        &decode_file(
            &json!({"id":"p","name":"anim.webp","kind":"drive#file","mime_type":"video/webp_pipe"}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(webp_pipe.category, EntryCategory::Image);
    // A name without an extension must not become video.
    let results = decode_entry(
        &decode_file(
            &json!({"id":"r","name":"Results","kind":"drive#file","mime_type":"application/octet-stream"}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(results.category, EntryCategory::Other);
    // Office documents are unchanged.
    let docx = decode_entry(
        &decode_file(
            &json!({"id":"o","name":"report.docx","kind":"drive#file","mime_type":"application/vnd.openxmlformats-officedocument.wordprocessingml.document"}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(docx.category, EntryCategory::Doc);
}
