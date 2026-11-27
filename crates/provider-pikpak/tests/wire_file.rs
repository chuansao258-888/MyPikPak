use mypikpak_domain::drive::{EntryCategory, EntryKind};
use mypikpak_provider_pikpak::wire::{decode_entry, decode_file, decode_page};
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
