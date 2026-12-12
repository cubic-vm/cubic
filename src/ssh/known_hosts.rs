use crate::error::Result;
use russh::keys::ssh_key::PublicKey;
use std::fmt;

/// Known hosts file of an instance, keyed by the `HostKeyAlias` of its SSH config
pub struct KnownHosts {
    name: String,
    host_key: String,
}

impl KnownHosts {
    pub fn new(name: &str, host_key: &PublicKey) -> Result<Self> {
        Ok(Self {
            name: name.to_string(),
            host_key: host_key.to_openssh()?,
        })
    }
}

impl fmt::Display for KnownHosts {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        writeln!(f, "{} {}", self.name, self.host_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::TestKeys;

    #[test]
    fn test_to_string() {
        let host_key = TestKeys::build_public_key(1);
        let key_text = host_key.to_openssh().unwrap();

        let known_hosts = KnownHosts::new("demo", &host_key).unwrap();
        assert_eq!(known_hosts.to_string(), format!("demo {key_text}\n"));
    }
}
