//! Opaque grants for paths selected in native dialogs.

use std::{collections::HashMap, path::PathBuf, sync::Mutex};

use crate::platform::{pickers::DirectoryPicker, subtitle_ai::store::PartGrants};
use mypikpak_domain::error::DomainError;

enum Selection {
    Folder(PathBuf),
    File(PathBuf),
}

#[derive(Default)]
pub struct Grants {
    selections: Mutex<HashMap<String, Selection>>,
}

impl Grants {
    fn issue(&self, selection: Selection) -> Result<String, DomainError> {
        let id = crate::platform::token::confirmation_token().ok_or(DomainError::StorageFailed)?;
        mypikpak_core::sync::lock(&self.selections).insert(id.clone(), selection);
        Ok(id)
    }

    pub async fn pick_folder(
        &self,
        picker: &dyn DirectoryPicker,
    ) -> Result<Option<String>, DomainError> {
        picker
            .pick()
            .await?
            .map(|path| self.issue(Selection::Folder(path)))
            .transpose()
    }

    // reuse-ignore: selects a subtitle model and issues an opaque grant; torrent picker selects a torrent.
    pub async fn pick_file<R: tauri::Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
    ) -> Result<Option<String>, DomainError> {
        use crate::platform::file_dialog::{DialogErrorClass, OpenFileDialog, open_files};
        let paths = open_files(
            window,
            OpenFileDialog {
                title: "选择模型",
                filter: &[("模型", "*.gguf;*.bin"), ("所有文件", "*.*")],
                allow_multiple: false,
                error_class: DialogErrorClass::Subtitle,
            },
        )
        .await?;
        paths
            .into_iter()
            .next()
            .map(|path| self.issue(Selection::File(path)))
            .transpose()
    }

    /// The last name of the folder, which is all the page may see.
    pub fn folder_label(&self, grant: &str) -> Result<String, DomainError> {
        let path = self.folder(grant)?;
        Ok(path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "MyPikPak-AI".into()))
    }

    /// Ends a group of operations that used this grant.
    pub fn revoke(&self, id: &str) {
        mypikpak_core::sync::lock(&self.selections).remove(id);
    }
}

impl PartGrants for Grants {
    fn folder(&self, grant: &str) -> Result<PathBuf, DomainError> {
        match mypikpak_core::sync::lock(&self.selections).get(grant) {
            Some(Selection::Folder(path)) => Ok(path.clone()),
            _ => Err(DomainError::InvalidInput),
        }
    }

    fn file(&self, grant: &str) -> Result<PathBuf, DomainError> {
        match mypikpak_core::sync::lock(&self.selections).get(grant) {
            Some(Selection::File(path)) => Ok(path.clone()),
            _ => Err(DomainError::InvalidInput),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::pickers::{FakeDirectoryPicker, FakePick};

    #[tokio::test]
    async fn folder_grant_is_opaque_and_can_be_revoked() {
        let path = PathBuf::from(r"C:\private\models");
        let picker = FakeDirectoryPicker::new(FakePick::Path(path.clone()));
        let grants = Grants::default();
        let id = grants.pick_folder(&picker).await.unwrap().unwrap();
        assert!(!id.contains("private"));
        assert_eq!(grants.folder(&id).unwrap(), path);
        assert!(grants.file(&id).is_err());
        grants.revoke(&id);
        assert!(grants.folder(&id).is_err());
    }
}
