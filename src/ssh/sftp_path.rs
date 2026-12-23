use crate::error::{Error, FsOperation, Result};
use crate::view::{Console, Spinner, TransferView};
use russh::{Channel, client};
use russh_sftp::client::{SftpSession, error::Error as SftpError, fs::Metadata};
use russh_sftp::protocol::StatusCode;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::{self, fs};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio_util::io::InspectReader;

// SFTP always requires forward-slash paths, regardless of the host OS.
// PathBuf::push/join would insert the compile-target's native separator
// (backslash on Windows), corrupting remote paths, so remote joins are
// built as plain strings instead.
pub fn join_path_segment(base: &str, name: &str, is_remote: bool) -> String {
    if is_remote {
        format!("{}/{}", base.trim_end_matches('/'), name)
    } else {
        PathBuf::from(base)
            .join(name)
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Clone)]
pub struct SftpPath {
    pub sftp: Option<Rc<SftpSession>>,
    pub path: PathBuf,
}

impl SftpPath {
    pub async fn new(sftp: Option<Rc<SftpSession>>, path: PathBuf) -> Result<Self> {
        let mut target = Self { sftp, path };
        if target.path.file_name().is_none() {
            target.path = target.canonicalize(&target.path).await?;
        }
        Ok(target)
    }

    /// Turns an open channel of a guest into an SFTP session.
    pub async fn start_session(
        machine: &str,
        channel: Channel<client::Msg>,
    ) -> Result<Rc<SftpSession>> {
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|error| Error::from_sftp_session(machine, error))?;
        SftpSession::new(channel.into_stream())
            .await
            .map(Rc::new)
            .map_err(|error| Error::from_sftp_session(machine, error))
    }

    pub fn name(&self) -> Result<String> {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .ok_or_else(|| Error::InvalidPath(self.path.display().to_string()))
    }

    pub fn to_str(&self) -> &str {
        self.path.to_str().unwrap()
    }

    /// Returns nothing when the path is missing.
    pub async fn get_metadata(&self) -> Result<Option<Metadata>> {
        let Some(sftp) = &self.sftp else {
            return Ok(fs::metadata(&self.path).ok().as_ref().map(Metadata::from));
        };
        match sftp.metadata(self.to_str()).await {
            Ok(metadata) => Ok(Some(metadata)),
            Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(None),
            Err(e) => Err(Error::from_sftp(
                FsOperation::ReadMetadata,
                self.to_str(),
                e,
            )),
        }
    }

    pub async fn is_dir(&self) -> Result<bool> {
        Ok(self.get_metadata().await?.is_some_and(|m| m.is_dir()))
    }

    pub async fn get_size(&self) -> Result<u64> {
        let Some(metadata) = self.get_metadata().await? else {
            return Ok(0);
        };
        if metadata.is_regular() {
            return Ok(metadata.len());
        }
        let mut size = 0;
        if metadata.is_dir() {
            for entry in self.read_dir().await? {
                size += Box::pin(entry.get_size()).await?;
            }
        }
        Ok(size)
    }

    pub fn append(&self, name: &str) -> Self {
        let joined = join_path_segment(self.to_str(), name, self.sftp.is_some());
        Self {
            sftp: self.sftp.clone(),
            path: PathBuf::from(joined),
        }
    }

    pub async fn open_file(&self) -> Result<Box<dyn AsyncRead + Unpin>> {
        match &self.sftp {
            None => tokio::fs::File::open(self.path.clone())
                .await
                .map(|f| Box::new(f) as Box<dyn AsyncRead + Unpin>)
                .map_err(|e| Error::from_fs(FsOperation::OpenFile, &self.path, e)),
            Some(sftp) => sftp
                .open(self.to_str())
                .await
                .map(|f| Box::new(f) as Box<dyn AsyncRead + Unpin>)
                .map_err(|e| Error::from_sftp(FsOperation::OpenFile, self.to_str(), e)),
        }
    }

    pub async fn create_file(&self) -> Result<Box<dyn AsyncWrite + Unpin>> {
        match &self.sftp {
            None => tokio::fs::File::create(self.path.clone())
                .await
                .map(|f| Box::new(f) as Box<dyn AsyncWrite + Unpin>)
                .map_err(|e| Error::from_fs(FsOperation::CreateFile, &self.path, e)),
            Some(sftp) => sftp
                .create(self.to_str())
                .await
                .map(|f| Box::new(f) as Box<dyn AsyncWrite + Unpin>)
                .map_err(|e| Error::from_sftp(FsOperation::CreateFile, self.to_str(), e)),
        }
    }

    pub async fn copy_file(&self, target: &SftpPath, view: &mut TransferView) -> Result<()> {
        let source = self.open_file().await?;
        let mut reader = InspectReader::new(source, |data| {
            view.write_all(data).ok();
        });
        let mut file = target.create_file().await?;
        let result = tokio::io::copy(&mut reader, &mut file).await;
        result
            .and(file.shutdown().await)
            .map_err(|e| Error::from_fs(FsOperation::WriteFile, &target.path, e))
    }

    pub async fn read_dir(&self) -> Result<Vec<SftpPath>> {
        let mut children = Vec::new();
        match &self.sftp {
            None => {
                if let Ok(dir) = self.path.read_dir() {
                    for entry in dir.flatten() {
                        children.push(Self {
                            sftp: None,
                            path: entry.path(),
                        });
                    }
                }
            }
            Some(sftp) => {
                for entry in sftp
                    .read_dir(self.to_str())
                    .await
                    .map_err(|e| Error::from_sftp(FsOperation::ReadDir, self.to_str(), e))?
                {
                    children.push(self.append(&entry.file_name()));
                }
            }
        }
        Ok(children)
    }

    pub async fn create_path(&self) -> Result<()> {
        match &self.sftp {
            None => fs::create_dir(self.path.clone())
                .map_err(|e| Error::from_fs(FsOperation::CreateDir, &self.path, e)),
            Some(sftp) => sftp
                .create_dir(self.to_str())
                .await
                .map_err(|e| Error::from_sftp(FsOperation::CreateDir, self.to_str(), e)),
        }
    }

    /// Copies to exactly the target path and merges into existing folders.
    async fn copy_to(&self, target: &SftpPath, view: &mut TransferView) -> Result<()> {
        let Some(metadata) = self.get_metadata().await? else {
            return Ok(());
        };
        if metadata.is_regular() {
            self.copy_file(target, view).await?;
        } else if metadata.is_dir() {
            if !target.is_dir().await? {
                target.create_path().await?;
            }
            for entry in self.read_dir().await? {
                let entry_target = target.append(&entry.name()?);
                Box::pin(entry.copy_to(&entry_target, view)).await?;
            }
        }
        Ok(())
    }

    /// Resolves links and relative parts. The last part may be missing.
    async fn get_real_path(&self) -> Result<PathBuf> {
        if self.get_metadata().await?.is_none()
            && let (Some(parent), Some(name)) = (self.path.parent(), self.path.file_name())
        {
            let is_relative = parent.as_os_str().is_empty();
            let parent = if is_relative { Path::new(".") } else { parent };
            return Ok(self.canonicalize(parent).await?.join(name));
        }
        self.canonicalize(&self.path).await
    }

    async fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        let Some(sftp) = &self.sftp else {
            return fs::canonicalize(path)
                .map_err(|e| Error::from_fs(FsOperation::ReadMetadata, path, e));
        };
        let path = path.to_str().unwrap();
        sftp.canonicalize(path)
            .await
            .map(PathBuf::from)
            .map_err(|e| Error::from_sftp(FsOperation::ReadMetadata, path, e))
    }

    pub async fn copy(
        &self,
        console: &Arc<Console>,
        target: SftpPath,
        name: &str,
        same_machine: bool,
    ) -> Result<()> {
        if self.get_metadata().await?.is_none() {
            return Err(Error::InvalidPath(self.path.display().to_string()));
        }

        // An existing folder receives the source as a new entry.
        let target = if target.is_dir().await? {
            target.append(&self.name()?)
        } else {
            target
        };
        if same_machine {
            let source_path = self.get_real_path().await?;
            // A target without a parent folder gets a clearer error on creation.
            let target_path = target.get_real_path().await;
            if target_path.is_ok_and(|path| path.starts_with(source_path)) {
                return Err(Error::CopyOntoItself(self.to_str().to_string()));
            }
        }

        let total = {
            let _spinner = Spinner::new(Arc::clone(console), format!("Scanning {name}"));
            self.get_size().await?
        };
        let message = format!("Copying {name}");
        let mut view = TransferView::new(Arc::clone(console), &message, Some(total));
        self.copy_to(&target, &mut view).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_join_path_segment_remote_uses_forward_slash() {
        let joined = join_path_segment("/home/cubic/dir1", "dir2", true);
        assert_eq!(joined, "/home/cubic/dir1/dir2");
    }

    #[test]
    fn test_join_path_segment_remote_nested_appends_contain_no_backslash() {
        let first = join_path_segment("/home/cubic", "dir1", true);
        let second = join_path_segment(&first, "file.txt", true);
        assert_eq!(second, "/home/cubic/dir1/file.txt");
        assert!(!second.contains('\\'));
    }

    #[test]
    fn test_join_path_segment_remote_trailing_slash_base() {
        let joined = join_path_segment("/home/cubic/", "dir1", true);
        assert_eq!(joined, "/home/cubic/dir1");
    }

    #[test]
    fn test_join_path_segment_local_matches_native_pathbuf_join() {
        let result = join_path_segment("base", "child", false);
        let expected = PathBuf::from("base")
            .join("child")
            .to_string_lossy()
            .into_owned();
        assert_eq!(result, expected);
    }
}
