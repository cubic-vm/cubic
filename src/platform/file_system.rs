use crate::error::{Error, FsOperation, Result};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

#[must_use]
pub struct FileLock {
    pub _handle: Box<dyn Send>,
}

pub trait ReadSeek: Read + Seek {}

impl<T: Read + Seek> ReadSeek for T {}

pub trait FileSystem {
    fn exists_path(&self, path: &Path) -> bool;
    fn get_path_size(&self, path: &Path) -> u64;
    fn get_available_space(&self, path: &Path) -> Option<u64>;
    fn create_dir(&self, path: &Path) -> Result<()>;
    fn remove_dir(&self, path: &Path) -> Result<()>;
    fn read_dir(&self, path: &Path) -> Result<Vec<PathBuf>>;
    fn create_file(&self, path: &Path) -> Result<Box<dyn Write>>;
    fn open_file(&self, path: &Path) -> Result<Box<dyn ReadSeek>>;
    fn rename_file(&self, from: &Path, to: &Path) -> Result<()>;
    fn copy_file(&self, from: &Path, to: &Path) -> Result<()>;
    fn remove_file(&self, path: &Path) -> Result<()>;
    fn lock_file(&self, path: &Path, wait: bool) -> Result<Option<FileLock>>;

    fn read_file_to_string(&self, path: &Path) -> Result<String> {
        let mut content = String::new();
        self.open_file(path)?
            .read_to_string(&mut content)
            .map_err(|e| Error::from_fs(FsOperation::ReadFile, path, e))?;
        Ok(content)
    }

    fn write_file(&self, path: &Path, contents: &[u8]) -> Result<()> {
        self.create_file(path)?
            .write_all(contents)
            .map_err(|e| Error::from_fs(FsOperation::WriteFile, path, e))
    }
}
