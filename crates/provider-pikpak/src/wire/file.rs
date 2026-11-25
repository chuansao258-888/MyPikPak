use super::WireDecodeError;
use super::flex::u64_opt;
use mypikpak_domain::drive::{
    DriveAncestor, DriveEntry, DriveEntryDetail, EntryCategory, EntryId, EntryKind,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct FileWire {
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub file_extension: Option<String>,
    #[serde(default)]
    pub folder_type: Option<String>,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default, deserialize_with = "u64_opt")]
    pub size: Option<u64>,
    #[serde(default)]
    pub modified_time: Option<String>,
    #[serde(default)]
    pub created_time: Option<String>,
    #[serde(default)]
    pub starred: Option<bool>,
    #[serde(default)]
    pub tags: Option<Vec<TagWire>>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub trashed: Option<bool>,
    #[serde(default)]
    pub delete_time: Option<String>,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct TagWire {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub r#type: Option<String>,
}

fn is_office_mime(mime: &str) -> bool {
    // PV1-19: only these families are documents; other application/vnd.*
    // (apk, rar, …) fall through to the extension-based mapping.
    mime.starts_with("application/vnd.ms-")
        || mime.starts_with("application/vnd.openxmlformats-officedocument.")
        || mime.starts_with("application/vnd.oasis.opendocument.")
}

fn category(f: &FileWire) -> EntryCategory {
    if f.kind.as_deref() == Some("drive#folder") {
        return EntryCategory::Folder;
    }
    let mime = f.mime_type.as_deref().unwrap_or("").to_ascii_lowercase();
    let extension = f
        .file_extension
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    if mime.starts_with("video/") || mime == "application/x-matroska" {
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
        extension_category(&extension).unwrap_or(EntryCategory::Other)
    }
}

fn extension_category(extension: &str) -> Option<EntryCategory> {
    match extension {
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" => Some(EntryCategory::Video),
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" => Some(EntryCategory::Audio),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" => Some(EntryCategory::Image),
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

pub fn decode_entry(f: &FileWire) -> Result<DriveEntry, WireDecodeError> {
    let id = f.id.as_deref().unwrap_or("");
    if id.is_empty() {
        return Err(WireDecodeError::Invalid);
    }
    let starred = f.starred.unwrap_or(false)
        || f.tags
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|t| t.r#type.as_deref() == Some("STAR") || t.name.as_deref() == Some("STAR"));
    Ok(DriveEntry {
        id: EntryId(id.to_owned()),
        name: f.name.clone().unwrap_or_default(),
        kind: if f.kind.as_deref() == Some("drive#folder") {
            EntryKind::Folder
        } else {
            EntryKind::File
        },
        category: category(f),
        size_bytes: f.size,
        modified_at: f.modified_time.clone(),
        starred,
    })
}

pub fn decode_detail(value: &Value) -> Result<DriveEntryDetail, WireDecodeError> {
    let wire: FileWire =
        serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)?;
    let entry = decode_entry(&wire)?;
    Ok(DriveEntryDetail {
        entry,
        location_path: Vec::<DriveAncestor>::new(),
        created_at: wire.created_time,
        folder_stats: None,
    })
}

pub fn decode_file(value: &Value) -> Result<FileWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}
