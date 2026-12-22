use crate::error::{Error, FsOperation, Result};
use crate::models::{DataSize, Snapshot};
use crate::platform::{FileSystem, ReadSeek};
use crate::qcow::QcowImage;
use std::io::{self, SeekFrom};
use std::path::Path;

const MAGIC: &[u8] = b"QFI\xfb";
const HEADER_SIZE: usize = 72;
const SNAPSHOT_HEADER_SIZE: usize = 40;
const MAX_SNAPSHOTS: u32 = 65536;

#[derive(Default)]
pub struct QcowReader;

impl QcowReader {
    pub fn new() -> Self {
        Self
    }

    pub fn read(&self, fs: &dyn FileSystem, path: &Path) -> Result<QcowImage> {
        let mut file = fs.open_file(path)?;
        let mut header = [0; HEADER_SIZE];
        file.read_exact(&mut header)
            .map_err(|e| Error::from_fs(FsOperation::ReadFile, path, e))?;

        let version = Self::read_u32(&header, 4);
        let count = Self::read_u32(&header, 60);
        let is_supported = (2..=3).contains(&version) && count <= MAX_SNAPSHOTS;
        if !header.starts_with(MAGIC) || !is_supported {
            return Err(Error::InvalidDiskImage(path.to_path_buf()));
        }

        let offset = Self::read_u64(&header, 64);
        let snapshots = file
            .seek(SeekFrom::Start(offset))
            .and_then(|_| (0..count).map(|_| Self::read_snapshot(&mut file)).collect())
            .map_err(|e| Error::from_fs(FsOperation::ReadFile, path, e))?;

        Ok(QcowImage {
            virtual_size: DataSize::new(Self::read_u64(&header, 24) as usize),
            snapshots,
        })
    }

    fn read_snapshot(file: &mut dyn ReadSeek) -> io::Result<Snapshot> {
        let mut header = [0; SNAPSHOT_HEADER_SIZE];
        file.read_exact(&mut header)?;
        let id_size = usize::from(Self::read_u16(&header, 12));
        let name_size = usize::from(Self::read_u16(&header, 14));
        let skipped = i64::from(Self::read_u32(&header, 36)) + id_size as i64;

        file.seek(SeekFrom::Current(skipped))?;
        let mut name = vec![0; name_size];
        file.read_exact(&mut name)?;

        // Entries are padded to a multiple of 8 bytes
        let size = SNAPSHOT_HEADER_SIZE as i64 + skipped + name_size as i64;
        let padding = (8 - size % 8) % 8;
        file.seek(SeekFrom::Current(padding))?;

        Ok(Snapshot {
            name: String::from_utf8_lossy(&name).into_owned(),
        })
    }

    fn read_u16(bytes: &[u8], offset: usize) -> u16 {
        u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
    }

    fn read_u32(bytes: &[u8], offset: usize) -> u32 {
        (u32::from(Self::read_u16(bytes, offset)) << 16)
            | u32::from(Self::read_u16(bytes, offset + 2))
    }

    fn read_u64(bytes: &[u8], offset: usize) -> u64 {
        (u64::from(Self::read_u32(bytes, offset)) << 32)
            | u64::from(Self::read_u32(bytes, offset + 4))
    }
}

#[cfg(test)]
pub struct QcowFixture;

#[cfg(test)]
impl QcowFixture {
    pub fn build(virtual_size: u64, snapshots: &[&str]) -> Vec<u8> {
        let table_offset = 104_u64;
        let mut image = b"QFI\xfb".to_vec();
        image.extend(3_u32.to_be_bytes());
        image.resize(24, 0);
        image.extend(virtual_size.to_be_bytes());
        image.resize(60, 0);
        image.extend((snapshots.len() as u32).to_be_bytes());
        image.extend(table_offset.to_be_bytes());
        image.resize(table_offset as usize, 0);

        for (index, name) in snapshots.iter().enumerate() {
            let id = (index + 1).to_string();
            let mut entry = vec![0; 12];
            entry.extend((id.len() as u16).to_be_bytes());
            entry.extend((name.len() as u16).to_be_bytes());
            entry.resize(36, 0);
            entry.extend(24_u32.to_be_bytes());
            entry.resize(40 + 24, 0);
            entry.extend(id.as_bytes());
            entry.extend(name.as_bytes());
            entry.resize(entry.len().next_multiple_of(8), 0);
            image.extend(entry);
        }
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::SystemMock;

    const IMAGE: &str = "/data/machines/test/machine.img";
    const SIZE: u64 = 100 * 1024 * 1024 * 1024;

    fn read(content: &[u8]) -> Result<QcowImage> {
        let system = SystemMock::new().add_file(IMAGE, content);
        QcowReader::new().read(&system, Path::new(IMAGE))
    }

    #[test]
    fn test_read_returns_the_virtual_size_and_snapshots() {
        // The name lengths cover entries with and without padding
        let names = ["clean", "aligned", "before-upgrade"];
        let image = read(&QcowFixture::build(SIZE, &names)).unwrap();

        assert_eq!(image.virtual_size.get_bytes() as u64, SIZE);
        let found: Vec<_> = image.snapshots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(found, names);
    }

    #[test]
    fn test_read_rejects_other_formats() {
        let mut wrong_magic = QcowFixture::build(SIZE, &[]);
        wrong_magic[0] = b'X';
        let mut wrong_version = QcowFixture::build(SIZE, &[]);
        wrong_version[7] = 4;

        for content in [wrong_magic, wrong_version] {
            assert!(matches!(read(&content), Err(Error::InvalidDiskImage(_))));
        }
    }

    #[test]
    fn test_read_rejects_a_cut_off_image() {
        let content = QcowFixture::build(SIZE, &["clean"]);

        for size in [50, 150] {
            let result = read(&content[..size]);
            assert!(matches!(result, Err(Error::FileSystem { .. })));
        }
    }
}
