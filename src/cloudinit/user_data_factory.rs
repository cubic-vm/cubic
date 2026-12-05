use crate::error::Result;
use crate::models::{Instance, TimezoneName};
use russh::keys::ssh_key::{LineEnding, PrivateKey, PublicKey};

pub struct UserDataFactory;

impl UserDataFactory {
    pub fn create(
        &self,
        instance: &Instance,
        client_key: Option<&PublicKey>,
        host_key: Option<&PrivateKey>,
        timezone: &TimezoneName,
    ) -> Result<String> {
        let pubkey = match client_key {
            Some(key) => key.to_openssh()?,
            None => String::new(),
        };
        let user = &instance.user;
        let shell = instance.get_shell();
        let privilege_tool = match instance.get_privilege_tool() {
            "doas" => format!("doas: [permit nopass {user}]"),
            _ => "sudo: ALL=(ALL) NOPASSWD:ALL".to_string(),
        };
        let host_keys = match host_key {
            Some(key) => {
                let public_key = key.public_key().to_openssh()?;
                let private_key: String = key
                    .to_openssh(LineEnding::LF)?
                    .lines()
                    .map(|line| format!("    {line}\n"))
                    .collect();
                format!(
                    "ssh_deletekeys: true\n\
                     ssh_genkeytypes: []\n\
                     ssh_keys:\n\
                     \u{20}\u{20}ed25519_private: |\n\
                     {private_key}\
                     \u{20}\u{20}ed25519_public: {public_key}\n"
                )
            }
            None => "ssh_genkeytypes: [ed25519]\n".to_string(),
        };

        Ok(format!(
            "\
            #cloud-config\n\
            users:\n\
            \u{20}\u{20}- name: {user}\n\
            \u{20}\u{20}\u{20}\u{20}lock_passwd: false\n\
            \u{20}\u{20}\u{20}\u{20}hashed_passwd: \"*\"\n\
            \u{20}\u{20}\u{20}\u{20}ssh_authorized_keys: [{pubkey}]\n\
            \u{20}\u{20}\u{20}\u{20}shell: {shell}\n\
            \u{20}\u{20}\u{20}\u{20}{privilege_tool}\n\
            resize_rootfs: noblock\n\
            {host_keys}\
            timezone: {timezone}\n\
            write_files:\n\
            \u{20}\u{20}- path: /etc/ssh/sshd_config.d/10-cubic.conf\n\
            \u{20}\u{20}\u{20}\u{20}content: \"AcceptEnv *\\n\"\n"
        ))
    }
}

#[cfg(test)]
mod tests {
    pub use super::*;
    use crate::models::UserName;
    use crate::ssh::TestKeys;
    use std::str::FromStr;

    fn build_instance(os: Option<&str>) -> Instance {
        Instance {
            user: UserName::from_str("tux").unwrap(),
            os: os.map(str::to_string),
            ..Instance::default()
        }
    }

    fn build_timezone() -> TimezoneName {
        TimezoneName::from_str("Region/City").unwrap()
    }

    #[test]
    fn test_write_user_data() {
        let instance = build_instance(None);
        let client_key = TestKeys::build_public_key(2);
        let host_key = TestKeys::build_private_key(1);
        let actual = UserDataFactory
            .create(
                &instance,
                Some(&client_key),
                Some(&host_key),
                &build_timezone(),
            )
            .unwrap();
        let client_text = client_key.to_openssh().unwrap();
        let host_text = host_key.public_key().to_openssh().unwrap();
        let private_text: String = host_key
            .to_openssh(LineEnding::LF)
            .unwrap()
            .lines()
            .map(|line| format!("    {line}\n"))
            .collect();
        let expected = format!(
            r#"#cloud-config
users:
  - name: tux
    lock_passwd: false
    hashed_passwd: "*"
    ssh_authorized_keys: [{client_text}]
    shell: /bin/bash
    sudo: ALL=(ALL) NOPASSWD:ALL
resize_rootfs: noblock
ssh_deletekeys: true
ssh_genkeytypes: []
ssh_keys:
  ed25519_private: |
{private_text}  ed25519_public: {host_text}
timezone: Region/City
write_files:
  - path: /etc/ssh/sshd_config.d/10-cubic.conf
    content: "AcceptEnv *\n"
"#
        );
        assert_eq!(
            actual, expected,
            "\nActual: {actual}\nExpected: {expected}\n"
        )
    }

    #[test]
    fn test_write_user_data_for_alpine() {
        let instance = build_instance(Some("alpine:3.22"));
        let client_key = TestKeys::build_public_key(2);
        let actual = UserDataFactory
            .create(&instance, Some(&client_key), None, &build_timezone())
            .unwrap();
        let client_text = client_key.to_openssh().unwrap();
        let expected = format!(
            r#"#cloud-config
users:
  - name: tux
    lock_passwd: false
    hashed_passwd: "*"
    ssh_authorized_keys: [{client_text}]
    shell: /bin/ash
    doas: [permit nopass tux]
resize_rootfs: noblock
ssh_genkeytypes: [ed25519]
timezone: Region/City
write_files:
  - path: /etc/ssh/sshd_config.d/10-cubic.conf
    content: "AcceptEnv *\n"
"#
        );
        assert_eq!(
            actual, expected,
            "\nActual: {actual}\nExpected: {expected}\n"
        )
    }
}
