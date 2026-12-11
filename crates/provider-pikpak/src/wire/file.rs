use super::WireDecodeError;
use super::flex::{bool_opt, text_opt, u64_lenient};
use mypikpak_domain::drive::{
    DriveAncestor, DriveEntry, DriveEntryDetail, EntryCategory, EntryId, EntryKind,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct FileWire {
    #[serde(default, deserialize_with = "text_opt")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub mime_type: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub file_extension: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub folder_type: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub phase: Option<String>,
    #[serde(default, deserialize_with = "u64_lenient")]
    pub size: Option<u64>,
    #[serde(default, deserialize_with = "text_opt")]
    pub hash: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub modified_time: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub created_time: Option<String>,
    #[serde(default, deserialize_with = "text_opt", skip_serializing)]
    pub thumbnail_link: Option<String>,
    #[serde(default, deserialize_with = "bool_opt")]
    pub starred: Option<bool>,
    #[serde(default, deserialize_with = "tags_opt")]
    pub tags: Option<Vec<TagWire>>,
    #[serde(default, deserialize_with = "text_opt")]
    pub parent_id: Option<String>,
    #[serde(default, deserialize_with = "bool_opt")]
    pub trashed: Option<bool>,
    #[serde(default, deserialize_with = "text_opt")]
    pub delete_time: Option<String>,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct TagWire {
    #[serde(default, deserialize_with = "text_opt")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    pub r#type: Option<String>,
}

/// Lenient tags read (PV-02): keep only object elements; a non-array `tags`
/// or scalar elements degrade to a shorter/empty list instead of failing the
/// whole page.
fn tags_opt<'de, D>(deserializer: D) -> Result<Option<Vec<TagWire>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Array(items)) => {
            let tags: Vec<TagWire> = items
                .iter()
                .filter_map(|item| serde_json::from_value(item.clone()).ok())
                .collect();
            Some(tags)
        }
        _ => None,
    })
}

fn is_office_mime(mime: &str) -> bool {
    // PV1-19: only these families are documents; other application/vnd.*
    // (apk, rar, …) fall through to the extension-based mapping.
    mime.starts_with("application/vnd.ms-")
        || mime.starts_with("application/vnd.openxmlformats-officedocument.")
        || mime.starts_with("application/vnd.oasis.opendocument.")
}

// API-I44 (official): video/audio are decided by exact extension before MIME,
// so a mislabeled .wmv (e.g. application/octet-stream) stays playable.
const VIDEO_EXTENSIONS: &[&str] = &[
    "wmv", "asf", "asx", "rm", "rmvb", "mpg", "mpeg", "mpe", "3gp", "mov", "mp4", "webm", "m4v",
    "avi", "mkv", "flv", "f4v", "vob", "ts", "xv", "m2ts", "mts",
];
const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "midi", "cda", "mp3", "mp3pro", "wma", "sacd", "vqf", "ra", "voc", "au", "aif", "snd",
    "aac", "flac", "ape", "m4a", "ogg",
];

/// Lowercased extension for the API-I44 rule: `file_extension` with or
/// without a leading dot; if absent, the part of `name` after the last dot.
fn entry_extension(f: &FileWire) -> String {
    let declared = f.file_extension.as_deref().unwrap_or("").trim();
    if !declared.is_empty() {
        return declared.trim_start_matches('.').to_ascii_lowercase();
    }
    match f.name.as_deref().unwrap_or("").rsplit_once('.') {
        Some((_, ext)) => ext.to_ascii_lowercase(),
        None => String::new(),
    }
}

pub(crate) fn category(f: &FileWire) -> EntryCategory {
    if f.kind.as_deref() == Some("drive#folder") {
        return EntryCategory::Folder;
    }
    let mime = f.mime_type.as_deref().unwrap_or("").to_ascii_lowercase();
    let media_extension = entry_extension(f);
    if VIDEO_EXTENSIONS.contains(&media_extension.as_str()) {
        return EntryCategory::Video;
    }
    if AUDIO_EXTENSIONS.contains(&media_extension.as_str()) {
        return EntryCategory::Audio;
    }
    if (mime.starts_with("video/") && mime != "video/webp_pipe") || mime == "application/x-matroska"
    {
        EntryCategory::Video
    } else if mime.starts_with("image/") {
        EntryCategory::Image
    } else if mime.starts_with("audio/") {
        EntryCategory::Audio
    } else if mime.contains("pdf")
        || mime.contains("text")
        || mime == "application/msword"
        || is_office_mime(&mime)
    {
        EntryCategory::Doc
    } else if matches!(
        mime.as_str(),
        "application/zip"
            | "application/x-7z-compressed"
            | "application/x-rar-compressed"
            | "application/gzip"
    ) {
        EntryCategory::Archive
    } else {
        extension_category(&media_extension).unwrap_or(EntryCategory::Other)
    }
}

fn extension_category(extension: &str) -> Option<EntryCategory> {
    match extension {
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" => Some(EntryCategory::Video),
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" => Some(EntryCategory::Audio),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "heic" | "heif" | "avif"
        | "tif" | "tiff" | "ico" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf" | "orf"
        | "rw2" | "psd" | "jxl" => Some(EntryCategory::Image),
        "pdf" | "txt" | "md" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv"
        | "epub" => Some(EntryCategory::Doc),
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" => Some(EntryCategory::Archive),
        _ => None,
    }
}

impl std::fmt::Debug for FileWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileWire")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish()
    }
}

fn image_dimension(params: Option<&Value>, name: &str) -> Option<u32> {
    let value = params?.get(name)?;
    let n = value
        .as_u64()
        .or_else(|| value.as_str()?.parse::<u64>().ok())?;
    u32::try_from(n).ok().filter(|n| *n > 0)
}

pub fn decode_entry(f: &FileWire) -> Result<DriveEntry, WireDecodeError> {
    // Only an unusable key drops a row: without an id the entry cannot be
    // opened, starred or de-duplicated, so the official client discards it too.
    let id = f.id.as_deref().unwrap_or("").trim();
    if id.is_empty() {
        return Err(WireDecodeError::Field("id"));
    }
    let starred = f.starred.unwrap_or(false)
        || f.tags
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|t| t.r#type.as_deref() == Some("STAR") || t.name.as_deref() == Some("STAR"));
    Ok(DriveEntry {
        width: image_dimension(f.params.as_ref(), "width"),
        height: image_dimension(f.params.as_ref(), "height"),
        id: EntryId(id.to_owned()),
        name: f.name.clone().unwrap_or_default(),
        kind: if f.kind.as_deref() == Some("drive#folder") {
            EntryKind::Folder
        } else {
            EntryKind::File
        },
        category: category(f),
        size_bytes: f.size,
        content_hash: if f.kind.as_deref() == Some("drive#folder") {
            None
        } else {
            let value = serde_json::json!({"params": f.params, "hash": f.hash});
            super::links::content_id(&value)
        },
        modified_at: f.modified_time.clone(),
        created_at: f.created_time.clone(),
        starred,
    })
}

fn extract_detail_params(params: Option<&Value>) -> (Option<String>, Option<String>) {
    let Some(map) = params.and_then(Value::as_object) else {
        return (None, None);
    };
    let read = |key: &str| {
        map.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    (read("platform"), read("url"))
}

pub fn decode_detail(value: &Value) -> Result<DriveEntryDetail, WireDecodeError> {
    let wire: FileWire =
        serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)?;
    decode_detail_wire(wire)
}

pub fn decode_detail_wire(wire: FileWire) -> Result<DriveEntryDetail, WireDecodeError> {
    let entry = decode_entry(&wire)?;
    let (add_source, source_link) = extract_detail_params(wire.params.as_ref());
    Ok(DriveEntryDetail {
        entry,
        location_path: Vec::<DriveAncestor>::new(),
        created_at: wire.created_time,
        folder_stats: None,
        add_source,
        source_link,
    })
}

pub fn decode_file(value: &Value) -> Result<FileWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}
