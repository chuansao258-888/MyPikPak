use super::commit::{delete_matching, remove_dir_if_empty, remove_file_if_exists};
use super::identity::{handle_identity, path_identity, path_size, volume_serial};
use super::staging::{HandleSegmentedWriter, HandleWriter, prepared_dir, staging_name};
use super::*;

impl TransferFileSystem for WindowsTransferFs {
    fn create_staging<'a>(
        &'a self,
        id: &'a TransferId,
        owner: &'a str,
    ) -> TransferFuture<'a, StagingFile> {
        let root = self.staging_root.clone();
        let name = staging_name(id, owner);
        let owner = owner.to_owned();
        fs_io(move || {
            std::fs::create_dir_all(&root).map_err(|_| DomainError::FileFailed)?;
            let path = root.join(&name);
            let handle = open(
                &path,
                GENERIC_WRITE,
                FILE_SHARE_READ,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
            )?;
            let identity = handle_identity(handle);
            unsafe { CloseHandle(handle) };
            Ok(StagingFile {
                path: PrivatePath(path.to_string_lossy().into_owned()),
                owner,
                identity,
            })
        })
    }

    fn staging_size<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, Option<u64>> {
        let path = PathBuf::from(&path.0);
        fs_io(move || Ok(path_size(&path)))
    }

    fn file_identity<'a>(
        &'a self,
        path: &'a PrivatePath,
    ) -> TransferFuture<'a, Option<FileIdentity>> {
        let path = PathBuf::from(&path.0);
        fs_io(move || Ok(path_identity(&path)))
    }

    fn open_append<'a>(
        &'a self,
        path: &'a PrivatePath,
        offset: u64,
    ) -> TransferFuture<'a, Box<dyn StagingWriter>> {
        let path = PathBuf::from(&path.0);
        fs_io(move || {
            let handle = open(
                &path,
                FILE_GENERIC_WRITE,
                FILE_SHARE_READ,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
            )?;
            let mut size = 0i64;
            let sized = unsafe { GetFileSizeEx(handle, &mut size) } != 0;
            if !sized || (size as u64) < offset {
                unsafe { CloseHandle(handle) };
                return Err(DomainError::FileFailed);
            }
            let positioned = unsafe {
                SetFilePointerEx(handle, offset as i64, std::ptr::null_mut(), FILE_BEGIN)
            } != 0;
            let truncated = unsafe { SetEndOfFile(handle) } != 0;
            if !positioned || !truncated {
                unsafe { CloseHandle(handle) };
                return Err(DomainError::FileFailed);
            }
            Ok(Box::new(HandleWriter {
                handle: Arc::new(unsafe { OwnedHandle::from_raw_handle(handle) }),
            }) as Box<dyn StagingWriter>)
        })
    }

    fn open_segmented<'a>(
        &'a self,
        path: &'a PrivatePath,
        total_size: u64,
    ) -> TransferFuture<'a, Arc<dyn SegmentedWriter>> {
        let path = PathBuf::from(&path.0);
        fs_io(move || {
            let handle = open(
                &path,
                FILE_GENERIC_WRITE,
                FILE_SHARE_READ,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
            )?;
            let positioned = unsafe {
                SetFilePointerEx(handle, total_size as i64, std::ptr::null_mut(), FILE_BEGIN)
            } != 0;
            let sized = unsafe { SetEndOfFile(handle) } != 0;
            if !positioned || !sized {
                unsafe { CloseHandle(handle) };
                return Err(DomainError::FileFailed);
            }
            let file = unsafe { File::from_raw_handle(handle) };
            Ok(Arc::new(HandleSegmentedWriter {
                file: Arc::new(file),
            }) as Arc<dyn SegmentedWriter>)
        })
    }

    fn prepare_commit<'a>(
        &'a self,
        staging: &'a StagingFile,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        _owner: &'a str,
    ) -> TransferFuture<'a, PreparedCommit> {
        let staging_path = PathBuf::from(&staging.path.0);
        let staging = staging.clone();
        let destination = destination.clone();
        let relative_dir = relative_dir.to_owned();
        fs_io(move || {
            if path_size(&staging_path).is_none() {
                return Err(DomainError::FileFailed);
            }
            let dest_dir = Path::new(&destination.0).join(&relative_dir);
            let same_volume = match (volume_serial(&staging_path), volume_serial(&dest_dir)) {
                (Some(source), Some(target)) => source == target,
                _ => false,
            };
            if same_volume {
                return Ok(PreparedCommit {
                    source_path: staging.path.clone(),
                    source_identity: path_identity(&staging_path),
                    cross_volume: false,
                });
            }
            let dir = prepared_dir(&destination);
            std::fs::create_dir_all(&dir).map_err(|_| DomainError::FileFailed)?;
            let name = staging_path
                .file_name()
                .ok_or(DomainError::FileFailed)?
                .to_owned();
            let target = dir.join(name);
            let mut source = File::open(&staging_path).map_err(|_| DomainError::FileFailed)?;
            let mut copy = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(|_| DomainError::FileFailed)?;
            std::io::copy(&mut source, &mut copy)
                .and_then(|_| copy.sync_all())
                .map_err(|_| DomainError::FileFailed)?;
            let source_identity = handle_identity(copy.as_raw_handle());
            Ok(PreparedCommit {
                source_path: PrivatePath(target.to_string_lossy().into_owned()),
                source_identity,
                cross_volume: true,
            })
        })
    }

    fn finalize_commit<'a>(
        &'a self,
        prepared: &'a PreparedCommit,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        candidate: &'a str,
    ) -> TransferFuture<'a, CommitOutcome> {
        let source = PathBuf::from(&prepared.source_path.0);
        let expected = prepared.source_identity.clone();
        let cross_volume = prepared.cross_volume;
        let target = Path::new(&destination.0).join(relative_dir).join(candidate);
        fs_io(move || {
            if expected.is_some() && path_identity(&source) != expected {
                return Err(DomainError::FileFailed);
            }
            // No REPLACE_EXISTING: an existing target always wins.
            let moved = unsafe {
                MoveFileExW(
                    wide(&source.to_string_lossy()).as_ptr(),
                    wide(&target.to_string_lossy()).as_ptr(),
                    0,
                )
            };
            if moved != 0 {
                if cross_volume && let Some(parent) = source.parent() {
                    remove_dir_if_empty(parent);
                }
                return Ok(CommitOutcome::Committed(FinalFile {
                    path: PrivatePath(target.to_string_lossy().into_owned()),
                    identity: path_identity(&target),
                }));
            }
            match unsafe { GetLastError() } {
                ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS => Ok(CommitOutcome::NameTaken),
                _ if unsafe { GetFileAttributesW(wide(&target.to_string_lossy()).as_ptr()) }
                    != INVALID_FILE_ATTRIBUTES =>
                {
                    Ok(CommitOutcome::NameTaken)
                }
                _ => Err(DomainError::FileFailed),
            }
        })
    }

    fn discard_prepared<'a>(&'a self, prepared: &'a PreparedCommit) -> TransferFuture<'a, ()> {
        let prepared = prepared.clone();
        fs_io(move || {
            if prepared.cross_volume {
                let path = PathBuf::from(&prepared.source_path.0);
                if let Some(expected) = prepared.source_identity.as_ref() {
                    delete_matching(&path, expected)?;
                }
                if let Some(parent) = path.parent() {
                    remove_dir_if_empty(parent);
                }
            }
            Ok(())
        })
    }

    fn discard_orphan_prepared<'a>(
        &'a self,
        destination: &'a PrivatePath,
        id: &'a TransferId,
        owner: &'a str,
    ) -> TransferFuture<'a, ()> {
        let dir = prepared_dir(destination);
        let name = staging_name(id, owner);
        fs_io(move || {
            remove_file_if_exists(&dir.join(name))?;
            remove_dir_if_empty(&dir);
            Ok(())
        })
    }

    fn delete_owned_staging<'a>(
        &'a self,
        staging: &'a StagingFile,
    ) -> TransferFuture<'a, DeleteOutcome> {
        let root = self.staging_root.clone();
        let staging = staging.clone();
        fs_io(move || {
            let path = PathBuf::from(&staging.path.0);
            let owned_name = path
                .file_name()
                .map(|name| {
                    name.to_string_lossy()
                        .ends_with(&format!("-{}.part", staging.owner))
                })
                .unwrap_or(false);
            // TRF-D02: a path outside our staging root or without our owner
            // token can never hold a file we own, so there is nothing to delete.
            if path.parent() != Some(root.as_path()) || !owned_name {
                return Ok(DeleteOutcome::Missing);
            }
            if let Some(expected) = staging.identity.as_ref() {
                return delete_matching(&path, expected);
            }
            remove_file_if_exists(&path)?;
            Ok(DeleteOutcome::Deleted)
        })
    }

    fn delete_completed<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, DeleteOutcome> {
        let file = file.clone();
        fs_io(move || {
            let Some(expected) = file.identity.as_ref() else {
                return Ok(DeleteOutcome::IdentityMismatch);
            };
            delete_matching(Path::new(&file.path.0), expected)
        })
    }

    fn create_directory<'a>(
        &'a self,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
    ) -> TransferFuture<'a, ()> {
        let target = Path::new(&destination.0).join(relative_dir);
        fs_io(move || std::fs::create_dir_all(&target).map_err(|_| DomainError::FileFailed))
    }

    fn inspect_candidate<'a>(
        &'a self,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        candidate: &'a str,
    ) -> TransferFuture<'a, CandidateState> {
        let path = Path::new(&destination.0).join(relative_dir).join(candidate);
        fs_io(move || {
            let attributes = unsafe { GetFileAttributesW(wide(&path.to_string_lossy()).as_ptr()) };
            if attributes == INVALID_FILE_ATTRIBUTES {
                return Ok(CandidateState::Missing);
            }
            Ok(CandidateState::Present {
                path: PrivatePath(path.to_string_lossy().into_owned()),
                identity: path_identity(&path),
            })
        })
    }

    fn reveal<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, RevealOutcome> {
        let file = file.clone();
        let revealer = Arc::clone(&self.revealer);
        fs_io(move || {
            let path = Path::new(&file.path.0);
            if let Some(expected) = file.identity.as_ref() {
                if path_identity(path).as_ref() != Some(expected) {
                    return Ok(RevealOutcome::MissingOrReplaced);
                }
            } else if unsafe { GetFileAttributesW(wide(&path.to_string_lossy()).as_ptr()) }
                == INVALID_FILE_ATTRIBUTES
            {
                return Ok(RevealOutcome::MissingOrReplaced);
            }
            revealer.reveal(path)
        })
    }
}
