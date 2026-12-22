use crate::error::{Error, FsOperation, Result};
use crate::platform::{FileLock, FileSystem, OsSystem, ReadSeek};
use std::fs::{self, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use sysinfo::{DiskRefreshKind, Disks};

impl FileSystem for OsSystem {
    fn exists_path(&self, path: &Path) -> bool {
        path.exists()
    }

    fn get_path_size(&self, path: &Path) -> u64 {
        fs::metadata(path)
            .map(|metadata| {
                if metadata.is_dir() {
                    fs::read_dir(path)
                        .map(|dir| {
                            dir.flatten()
                                .map(|entry| self.get_path_size(&entry.path()))
                                .sum()
                        })
                        .unwrap_or_default()
                } else {
                    // Count blocks to leave out the holes of sparse files
                    #[cfg(unix)]
                    let size = std::os::unix::fs::MetadataExt::blocks(&metadata) * 512;
                    #[cfg(not(unix))]
                    let size = metadata.len();
                    size
                }
            })
            .unwrap_or_default()
    }

    fn get_available_space(&self, path: &Path) -> Option<u64> {
        let path = path.canonicalize().ok()?;

        Disks::new_with_refreshed_list_specifics(DiskRefreshKind::nothing().with_storage())
            .ok()?
            .iter()
            .filter(|disk| path.starts_with(disk.mount_point()))
            .max_by_key(|disk| disk.mount_point().as_os_str().len())
            .map(|disk| disk.available_space())
    }

    fn create_dir(&self, path: &Path) -> Result<()> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }

        builder
            .create(path)
            .map_err(|e| Error::from_fs(FsOperation::CreateDir, path, e))
    }

    fn remove_dir(&self, path: &Path) -> Result<()> {
        fs::remove_dir_all(path).map_err(|e| Error::from_fs(FsOperation::RemoveDir, path, e))
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<PathBuf>> {
        fs::read_dir(path)
            .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
            .map_err(|e| Error::from_fs(FsOperation::ReadDir, path, e))
    }

    fn create_file(&self, path: &Path) -> Result<Box<dyn Write>> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        options
            .open(path)
            .map(|f| Box::new(f) as Box<dyn Write>)
            .map_err(|e| Error::from_fs(FsOperation::CreateFile, path, e))
    }

    fn open_file(&self, path: &Path) -> Result<Box<dyn ReadSeek>> {
        fs::File::open(path)
            .map(|f| Box::new(f) as Box<dyn ReadSeek>)
            .map_err(|e| Error::from_fs(FsOperation::OpenFile, path, e))
    }

    fn rename_file(&self, from: &Path, to: &Path) -> Result<()> {
        fs::rename(from, to).map_err(|e| Error::RenameFile {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            source: e,
        })
    }

    fn copy_file(&self, from: &Path, to: &Path) -> Result<()> {
        fs::copy(from, to).map(|_| ()).map_err(|e| Error::CopyFile {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            source: e,
        })
    }

    fn remove_file(&self, path: &Path) -> Result<()> {
        fs::remove_file(path).map_err(|e| Error::from_fs(FsOperation::RemoveFile, path, e))
    }

    fn lock_file(&self, path: &Path, wait: bool) -> Result<Option<FileLock>> {
        if let Some(parent) = path.parent() {
            self.create_dir(parent)?;
        }
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(|e| Error::from_fs(FsOperation::LockFile, path, e))?;
        let result = if wait {
            file.lock().map_err(TryLockError::Error)
        } else {
            file.try_lock()
        };
        match result {
            Ok(()) => Ok(Some(FileLock {
                _handle: Box::new(file),
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(Error::from_fs(FsOperation::LockFile, path, e)),
        }
    }
}
