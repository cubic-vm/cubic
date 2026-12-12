use crate::models::{Environment, Instance, UserName};
use std::fmt;
use std::path::PathBuf;

pub struct SshConfig {
    name: String,
    port: u16,
    user: UserName,
    identity_file: PathBuf,
    known_hosts_file: PathBuf,
}

impl SshConfig {
    pub fn new(env: &Environment, instance: &Instance) -> Self {
        Self {
            name: instance.name.clone(),
            port: instance.ssh_port,
            user: instance.user.clone(),
            identity_file: env.get_ssh_private_key_file(&instance.name),
            known_hosts_file: env.get_ssh_known_hosts_file(&instance.name),
        }
    }
}

impl fmt::Display for SshConfig {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let name = &self.name;
        let identity_file = self.identity_file.display();
        let known_hosts_file = self.known_hosts_file.display();
        writeln!(f, "Host {name} {name}.cubic")?;
        writeln!(f, "  HostName 127.0.0.1")?;
        writeln!(f, "  Port {}", self.port)?;
        writeln!(f, "  User {}", self.user)?;
        writeln!(f, "  IdentityFile \"{identity_file}\"")?;
        writeln!(f, "  IdentitiesOnly yes")?;
        writeln!(f, "  HostKeyAlias {name}")?;
        writeln!(f, "  UserKnownHostsFile \"{known_hosts_file}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn test_to_string() {
        let env = Environment::new(
            UserName::from_str("alice").unwrap(),
            PathBuf::from("/data"),
            PathBuf::from("/cache"),
        );
        let instance = Instance {
            name: "demo".to_string(),
            user: UserName::from_str("alice").unwrap(),
            ssh_port: 40881,
            ..Instance::default()
        };
        let identity_file = env.get_ssh_private_key_file("demo");
        let known_hosts_file = env.get_ssh_known_hosts_file("demo");

        assert_eq!(
            SshConfig::new(&env, &instance).to_string(),
            format!(
                "\
Host demo demo.cubic
  HostName 127.0.0.1
  Port 40881
  User alice
  IdentityFile \"{}\"
  IdentitiesOnly yes
  HostKeyAlias demo
  UserKnownHostsFile \"{}\"
",
                identity_file.display(),
                known_hosts_file.display()
            )
        );
    }
}
