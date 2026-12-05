use crate::error::{Error, Result};
use crate::models::Instance;
use std::io::Read;
use std::path::Path;
use std::str;

#[derive(Default)]
pub struct TomlInstanceDeserializer;

impl TomlInstanceDeserializer {
    pub fn new() -> Self {
        Self
    }

    pub fn deserialize(&self, name: &str, path: &Path, reader: &mut dyn Read) -> Result<Instance> {
        let mut data = String::new();
        reader
            .read_to_string(&mut data)
            .map_err(|error| Error::from_config(name, path, error))?;

        toml::from_str(&data)
            .map(|mut instance: Instance| {
                instance.name = name.to_string();
                instance
            })
            .map_err(|error| Error::from_config(name, path, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::TestKeys;
    use std::io::BufReader;

    #[test]
    fn test_deserialize_broken_file() {
        let broken_host_key = "cpus = 1\nmem = 1024\nssh_port = 2222\nssh_host_key = \"broken\"\n";
        for config in ["cpus = ", broken_host_key] {
            let reader = &mut BufReader::new(config.as_bytes());
            assert!(matches!(
                TomlInstanceDeserializer::new().deserialize("test", Path::new("/instance.toml"), reader),
                Err(Error::LoadInstanceConfigFailed { name, .. }) if name == "test"
            ));
        }
    }

    #[test]
    fn test_deserialize_minimal_config() {
        let reader = &mut BufReader::new(
            r#"
cpus = 1
mem = 1073741824
disk_capacity = 2361393152
ssh_port = 14357
"#
            .as_bytes(),
        );

        let instance = TomlInstanceDeserializer::new()
            .deserialize("test", Path::new("/instance.toml"), reader)
            .expect("Cannot parse config");
        assert_eq!(instance.name, "test");
        assert_eq!(instance.user.as_str(), "cubic");
        assert_eq!(instance.cpus, 1);
        assert_eq!(instance.mem.get_bytes(), 1073741824);
        assert_eq!(instance.ssh_port, 14357);
        assert!(instance.hostfwd.is_empty());
        assert_eq!(instance.execute, None);
        assert!(!instance.isolate);
        assert_eq!(instance.ssh_host_key, None);
        // A config written before the os field existed stays readable.
        assert_eq!(instance.os, None);
    }

    #[test]
    fn test_deserialize_full_config() {
        let host_key = TestKeys::build_public_key(1);
        let config = format!(
            r#"
user = "tux"
os = "debian:12"
cpus = 1
mem = 1073741824
disk_capacity = 2361393152
ssh_port = 14357
hostfwd = ["tcp:127.0.0.1:8000-:8000", "tcp:127.0.0.1:9000-:10000"]
execute = "sudo apt update"
isolate = true
ssh_host_key = "{}"
"#,
            host_key.to_openssh().unwrap()
        );
        let reader = &mut BufReader::new(config.as_bytes());

        let instance = TomlInstanceDeserializer::new()
            .deserialize("test", Path::new("/instance.toml"), reader)
            .expect("Cannot parse config");
        assert_eq!(instance.name, "test");
        assert_eq!(instance.user.as_str(), "tux");
        assert_eq!(instance.os.as_deref(), Some("debian:12"));
        assert_eq!(instance.cpus, 1);
        assert_eq!(instance.mem.get_bytes(), 1073741824);
        assert_eq!(instance.ssh_port, 14357);
        assert_eq!(
            instance
                .hostfwd
                .iter()
                .map(|rule| rule.to_qemu())
                .collect::<Vec<_>>(),
            ["tcp:127.0.0.1:8000-:8000", "tcp:127.0.0.1:9000-:10000"]
        );
        assert_eq!(instance.execute, Some("sudo apt update".to_string()));
        assert!(instance.isolate);
        assert_eq!(instance.ssh_host_key, Some(host_key));
    }

    #[test]
    fn test_deserialize_falls_back_to_default_user_instead_of_discarding_config() {
        let reader = &mut BufReader::new(
            r#"
user = "Bad Name"
cpus = 4
mem = 1073741824
disk_capacity = 2361393152
ssh_port = 14357
"#
            .as_bytes(),
        );

        let instance = TomlInstanceDeserializer::new()
            .deserialize("test", Path::new("/instance.toml"), reader)
            .expect("Cannot parse config");
        assert_eq!(instance.name, "test");
        assert_eq!(instance.user.as_str(), "cubic");
        assert_eq!(instance.cpus, 4);
        assert_eq!(instance.ssh_port, 14357);
    }
}
