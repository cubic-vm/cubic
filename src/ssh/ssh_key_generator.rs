use crate::error::{Error, Result};
use crate::platform::FileSystem;
use getrandom::SysRng;
use getrandom::rand_core::UnwrapErr;
use russh::keys::ssh_key::{Algorithm, LineEnding, PrivateKey};
use std::path::Path;

#[derive(Default)]
pub struct SshKeyGenerator;

impl SshKeyGenerator {
    pub fn new() -> Self {
        Self
    }

    pub fn generate_key(&self, system: &dyn FileSystem, path: &Path) -> Result<PrivateKey> {
        let key = PrivateKey::random(&mut UnwrapErr(SysRng), Algorithm::Ed25519)
            .map_err(|error| Error::GenerateSshKey(path.to_path_buf(), error))?;
        let text = key
            .to_openssh(LineEnding::LF)
            .map_err(|error| Error::GenerateSshKey(path.to_path_buf(), error))?;

        system.write_file(path, text.as_bytes())?;
        Ok(key)
    }

    pub fn read_key(&self, system: &dyn FileSystem, path: &Path) -> Result<PrivateKey> {
        PrivateKey::read_openssh(&mut system.open_file(path)?)
            .map_err(|error| Error::ReadSshKey(path.to_path_buf(), error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::SystemMock;

    #[test]
    fn test_generate_key_then_read_key_round_trips() {
        let system = SystemMock::new();
        let generator = SshKeyGenerator::new();
        let path = Path::new("/data/machines/test/ssh_client_key");

        let key = generator.generate_key(&system, path).unwrap();

        assert_eq!(generator.read_key(&system, path).unwrap(), key);
    }
}
