//! LUP-B11/B18: cursor-based portions and the end-of-directory comparison.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use mypikpak_core::transfers::ports::{FolderDirEntry, FolderPortion, FolderPortionFile};
use mypikpak_domain::error::DomainError;

use super::{checked_metadata, fingerprint, native_name, no_redirect, open_checked, private_path};

struct Child {
    key: String,
    path: PathBuf,
    directory: bool,
}

struct Directory {
    path: PathBuf,
    children: std::vec::IntoIter<Child>,
}

pub(super) struct PortionWalk {
    root: PathBuf,
    cursor: Option<String>,
    stack: Vec<Directory>,
    pending: Option<Child>,
    ordinal: usize,
    #[cfg(test)]
    reads: usize,
}

fn missing(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

impl PortionWalk {
    fn open(root: &Path, cursor: Option<&str>) -> Result<Self, DomainError> {
        let mut walk = Self {
            root: root.to_path_buf(),
            cursor: cursor.map(str::to_owned),
            stack: Vec::new(),
            pending: None,
            ordinal: 0,
            #[cfg(test)]
            reads: 0,
        };
        walk.descend(root.to_path_buf(), String::new())?;
        Ok(walk)
    }

    fn descend(&mut self, path: PathBuf, relative: String) -> Result<(), DomainError> {
        let mut children = Vec::new();
        let paths = super::read_capped_children(&path, self.stack.len() + 1)?;
        #[cfg(test)]
        {
            self.reads += 1;
        }
        for child in paths {
            let metadata = match checked_metadata(&child) {
                Err(_) if missing(&child) => continue,
                result => result?,
            };
            let directory = metadata.is_dir();
            if !directory && !metadata.is_file() {
                return Err(DomainError::SourceUnreadable);
            }
            let name = native_name(&child)?;
            let mut key = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            if directory {
                key.push('/');
            }
            // A directory sorts at its slash, before all of its own files.
            if self.cursor.as_deref().is_some_and(|cursor| {
                key.as_str() <= cursor && !(directory && cursor.starts_with(&key))
            }) {
                continue;
            }
            children.push(Child {
                key,
                path: child,
                directory,
            });
        }
        children.sort_by(|left, right| left.key.cmp(&right.key));
        self.stack.push(Directory {
            path,
            children: children.into_iter(),
        });
        Ok(())
    }

    fn next_file(&mut self) -> Result<Option<Child>, DomainError> {
        if let Some(file) = self.pending.take() {
            return Ok(Some(file));
        }
        while let Some(dir) = self.stack.last_mut() {
            let Some(child) = dir.children.next() else {
                self.stack.pop();
                continue;
            };
            if !child.directory {
                return Ok(Some(child));
            }
            let relative = child.key.trim_end_matches('/').to_owned();
            if let Err(error) = self.descend(child.path.clone(), relative)
                && !missing(&child.path)
            {
                return Err(error);
            }
        }
        Ok(None)
    }

    // reuse-ignore: walks local file paths; normalize_job_reason maps engine errors.
    fn take(&mut self, limit: usize) -> Result<FolderPortion, DomainError> {
        no_redirect(&self.root)?;
        if !checked_metadata(&self.root)?.is_dir() {
            return Err(DomainError::SourceUnreadable);
        }
        while let Some(directory) = self.stack.last() {
            if !missing(&directory.path) {
                no_redirect(&directory.path)?;
                break;
            }
            self.pending = None;
            self.stack.pop();
        }
        let mut files = Vec::new();
        while let Some(entry) = self.next_file()? {
            if files.len() >= limit {
                self.pending = Some(entry);
                break;
            }
            let file = match open_checked(&entry.path) {
                Err(_) if missing(&entry.path) => continue,
                result => result?,
            };
            if self.ordinal >= mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES {
                return Err(DomainError::UploadLimitExceeded);
            }
            let (relative_dir, name) = entry.key.rsplit_once('/').unwrap_or(("", &entry.key));
            files.push(portion_file(
                &entry.path,
                relative_dir,
                name,
                self.ordinal,
                &file,
            )?);
            self.ordinal += 1;
            self.cursor = Some(entry.key);
        }
        Ok(FolderPortion {
            files,
            exhausted: self.pending.is_none(),
        })
    }
}

pub(super) fn folder_portion_walk(
    kept: &mut Option<PortionWalk>,
    root: &Path,
    cursor: Option<&str>,
    limit: usize,
) -> Result<FolderPortion, DomainError> {
    let mut walk = match kept.take() {
        Some(walk) if walk.root == root && walk.cursor.as_deref() == cursor => walk,
        _ => PortionWalk::open(root, cursor)?,
    };
    let result = walk.take(limit)?;
    // Keep only the terminal cursor while the feeder drains marked paths.
    if !result.exhausted || walk.cursor.is_some() {
        *kept = Some(walk);
    }
    Ok(result)
}

fn portion_file(
    path: &Path,
    relative_dir: &str,
    name: &str,
    ordinal: usize,
    file: &fs::File,
) -> Result<FolderPortionFile, DomainError> {
    Ok(FolderPortionFile {
        path: private_path(path)?,
        name: name.to_owned(),
        relative_dir: relative_dir.to_owned(),
        ordinal: ordinal as u64,
        fingerprint: fingerprint(file)?,
    })
}

// reuse-ignore: validates and opens an ordered list using open_checked for each surviving file.
pub(super) fn read_marked_paths(
    root: &Path,
    paths: &[String],
) -> Result<Vec<FolderPortionFile>, DomainError> {
    no_redirect(root)?;
    drop(fs::read_dir(root).map_err(|_| DomainError::SourceUnreadable)?);
    let mut files = Vec::with_capacity(paths.len());
    'marked: for (ordinal, relative) in paths.iter().enumerate() {
        let segments = relative
            .split('/')
            .map(|segment| {
                let safe = mypikpak_core::transfers::state::sanitize_segment(segment)
                    .ok_or(DomainError::SourceUnreadable)?;
                if segment.contains(':') || (cfg!(windows) && safe != segment) {
                    return Err(DomainError::SourceUnreadable);
                }
                Ok((segment, safe))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let Some(((file_name, safe_name), directories)) = segments.split_last() else {
            return Err(DomainError::SourceUnreadable);
        };
        let mut path = root.to_path_buf();
        let mut relative_dir = String::new();
        for (segment, safe) in directories {
            path.push(segment);
            match checked_metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {}
                Err(_) if missing(&path) => continue 'marked,
                _ => return Err(DomainError::SourceUnreadable),
            }
            if !relative_dir.is_empty() {
                relative_dir.push('/');
            }
            relative_dir.push_str(safe);
        }
        path.push(file_name);
        let file = match open_checked(&path) {
            Err(_) if missing(&path) => continue,
            result => result?,
        };
        files.push(portion_file(
            &path,
            &relative_dir,
            safe_name,
            ordinal,
            &file,
        )?);
    }
    Ok(files)
}

pub(crate) fn folder_dirs_walk(root: &Path) -> Result<Vec<String>, DomainError> {
    let mut dirs = vec![String::new()];
    collect_dirs(root, "", 1, &mut dirs)?;
    Ok(dirs)
}

// reuse-ignore: collects directory names only; distinct from the file walks (LUP split, shared vocabulary only)
fn collect_dirs(
    dir: &Path,
    relative: &str,
    depth: usize,
    dirs: &mut Vec<String>,
) -> Result<(), DomainError> {
    for child in super::read_capped_children(dir, depth)? {
        let metadata = checked_metadata(&child)?;
        if metadata.is_dir() {
            let name = native_name(&child)?;
            let nested = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            dirs.push(nested.clone());
            collect_dirs(&child, &nested, depth + 1, dirs)?;
        }
    }
    Ok(())
}

// reuse-ignore: reads one directory's file metadata for the B18 compare; not the scan/portion walks (shared vocabulary only)
pub(crate) fn folder_dir_entries_walk(
    root: &Path,
    dir: &str,
) -> Result<Vec<FolderDirEntry>, DomainError> {
    let mut path = root.to_path_buf();
    for segment in dir.split('/').filter(|part| !part.is_empty()) {
        path.push(segment);
    }
    no_redirect(&path)?;
    let mut entries = Vec::new();
    for child in fs::read_dir(&path).map_err(|_| DomainError::SourceUnreadable)? {
        let child = child.map_err(|_| DomainError::SourceUnreadable)?;
        if entries.len() >= mypikpak_domain::limits::UPLOAD_JOB_MAX_DIR_ENTRIES {
            return Err(DomainError::UploadLimitExceeded);
        }
        let child_path = child.path();
        let metadata = checked_metadata(&child_path)?;
        if metadata.is_file() {
            entries.push(FolderDirEntry {
                name: native_name(&child_path)?,
                size: metadata.len(),
                path: private_path(&child_path)?,
            });
        }
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_key(file: &FolderPortionFile) -> String {
        if file.relative_dir.is_empty() {
            file.name.clone()
        } else {
            format!("{}/{}", file.relative_dir, file.name)
        }
    }

    #[test]
    fn lup_b2_27_reads_each_directory_once_and_restarts_at_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut expected = Vec::new();
        for n in 0..5 {
            let name = format!("dir{n}");
            fs::create_dir(root.join(&name)).unwrap();
            for i in 0..400 {
                let key = format!("{name}/{i:04}");
                fs::write(root.join(&key), b"x").unwrap();
                expected.push(key);
            }
        }
        fs::write(root.join("dir4.bin"), b"x").unwrap();
        expected.insert(1600, "dir4.bin".to_owned());
        let mut walk = PortionWalk::open(root, None).unwrap();
        let mut retained = Vec::new();
        let mut restarted = Vec::new();
        loop {
            let mut fresh = PortionWalk::open(root, restarted.last().map(String::as_str)).unwrap();
            let fresh_portion = fresh.take(150).unwrap();
            restarted.extend(fresh_portion.files.iter().map(file_key));
            let next = walk.take(150).unwrap();
            retained.extend(next.files.iter().map(file_key));
            if next.exhausted {
                break;
            }
        }
        assert_eq!(walk.reads, 6);
        assert_eq!(retained, expected);
        assert_eq!(restarted, expected);
        let mut last = PortionWalk::open(root, Some("dir4/0300")).unwrap();
        assert_eq!(last.take(150).unwrap().files.len(), 99);
        assert_eq!(last.reads, 2);
    }

    #[test]
    fn lup_b2_27_added_file_is_seen_by_fresh_read_and_end_check() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in ["a", "c"] {
            fs::write(root.join(name), b"x").unwrap();
        }
        let mut kept = None;
        assert_eq!(
            folder_portion_walk(&mut kept, root, None, 1).unwrap().files[0].name,
            "a"
        );
        fs::write(root.join("b"), b"x").unwrap();
        let next = folder_portion_walk(&mut kept, root, Some("a"), 1).unwrap();
        assert_eq!(next.files[0].name, "c");
        assert!(next.exhausted);
        let finished = kept.as_ref().unwrap();
        assert!(finished.stack.is_empty());
        assert!(
            folder_portion_walk(&mut kept, root, Some("c"), 1)
                .unwrap()
                .files
                .is_empty()
        );
        assert!(kept.as_ref().unwrap().stack.is_empty());
        let fresh = folder_portion_walk(&mut None, root, Some("a"), 1).unwrap();
        assert_eq!(fresh.files[0].name, "b");
        assert!(
            folder_dir_entries_walk(root, "")
                .unwrap()
                .iter()
                .any(|entry| entry.name == "b")
        );
    }

    #[test]
    fn lup_b2_27_deleted_pending_file_does_not_block_the_next_portion() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in ["a", "b", "c"] {
            fs::write(root.join(name), b"x").unwrap();
        }
        let mut kept = None;
        assert_eq!(
            folder_portion_walk(&mut kept, root, None, 1).unwrap().files[0].name,
            "a"
        );
        fs::remove_file(root.join("b")).unwrap();
        let next = folder_portion_walk(&mut kept, root, Some("a"), 1).unwrap();
        assert_eq!(next.files[0].name, "c");
        assert!(next.exhausted);
    }

    #[tokio::test]
    async fn lup_b2_05_11_marked_paths_skip_missing_and_preserve_input_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("sub")).unwrap();
        fs::write(root.join("sub/z"), b"abc").unwrap();
        fs::write(root.join("a"), b"de").unwrap();
        let paths = ["sub/z", "gone/file", "sub/gone", "a"].map(str::to_owned);
        let source = super::super::NativeSources::default();
        let root_path = private_path(root).unwrap();
        use mypikpak_core::transfers::ports::SourceGrants as _;
        let files = source
            .folder_portion_for_paths(&root_path, &paths)
            .await
            .unwrap();
        assert_eq!(
            files.iter().map(file_key).collect::<Vec<_>>(),
            ["sub/z", "a"]
        );
        assert_eq!(files[0].fingerprint.size_bytes, 3);
        assert_eq!(files[1].fingerprint.size_bytes, 2);
        assert_eq!(
            files[0].path,
            private_path(&root.join("sub").join("z")).unwrap()
        );
        assert!(matches!(
            read_marked_paths(&root.join("absent"), &paths),
            Err(DomainError::SourceUnreadable)
        ));
    }

    #[test]
    fn lup_b2_05_11_marked_paths_stay_in_the_root() {
        let dir = tempfile::tempdir().unwrap();
        for path in [
            "../outside",
            "missing/../../outside",
            "/outside",
            "a\\b",
            "C:/outside",
            "",
        ] {
            assert!(
                matches!(
                    read_marked_paths(dir.path(), &[path.to_owned()]),
                    Err(DomainError::SourceUnreadable)
                ),
                "{path}"
            );
        }
        fs::create_dir(dir.path().join("sub")).unwrap();
        assert!(matches!(
            read_marked_paths(dir.path(), &["sub".to_owned()]),
            Err(DomainError::SourceUnreadable)
        ));
    }
}
