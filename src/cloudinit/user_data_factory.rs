use crate::models::{Instance, TimezoneName};

pub struct UserDataFactory;

impl UserDataFactory {
    /// `host_key` holds the private and public host key of the guest.
    pub fn create(
        &self,
        instance: &Instance,
        pubkey: &str,
        host_key: Option<&(String, String)>,
        timezone: &TimezoneName,
    ) -> String {
        let user = &instance.user;
        let shell = instance.get_shell();
        let privilege_tool = match instance.get_privilege_tool() {
            "doas" => format!("doas: [permit nopass {user}]"),
            _ => "sudo: ALL=(ALL) NOPASSWD:ALL".to_string(),
        };
        let host_keys = match host_key {
            Some((private_key, public_key)) => {
                let private_key: String = private_key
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

        format!(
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
        )
    }
}

#[cfg(test)]
mod tests {
    pub use super::*;
    use crate::models::UserName;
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
        let host_key = (
            "-----BEGIN KEY-----\nb3Bl\n".to_string(),
            "ssh-ed25519 AAAA".to_string(),
        );
        let actual =
            UserDataFactory.create(&instance, "pubkey", Some(&host_key), &build_timezone());
        let expected = r#"#cloud-config
users:
  - name: tux
    lock_passwd: false
    hashed_passwd: "*"
    ssh_authorized_keys: [pubkey]
    shell: /bin/bash
    sudo: ALL=(ALL) NOPASSWD:ALL
resize_rootfs: noblock
ssh_deletekeys: true
ssh_genkeytypes: []
ssh_keys:
  ed25519_private: |
    -----BEGIN KEY-----
    b3Bl
  ed25519_public: ssh-ed25519 AAAA
timezone: Region/City
write_files:
  - path: /etc/ssh/sshd_config.d/10-cubic.conf
    content: "AcceptEnv *\n"
"#;
        assert_eq!(
            actual, expected,
            "\nActual: {actual}\nExpected: {expected}\n"
        )
    }

    #[test]
    fn test_write_user_data_for_alpine() {
        let instance = build_instance(Some("alpine:3.22"));
        let actual = UserDataFactory.create(&instance, "pubkey", None, &build_timezone());
        let expected = r#"#cloud-config
users:
  - name: tux
    lock_passwd: false
    hashed_passwd: "*"
    ssh_authorized_keys: [pubkey]
    shell: /bin/ash
    doas: [permit nopass tux]
resize_rootfs: noblock
ssh_genkeytypes: [ed25519]
timezone: Region/City
write_files:
  - path: /etc/ssh/sshd_config.d/10-cubic.conf
    content: "AcceptEnv *\n"
"#;
        assert_eq!(
            actual, expected,
            "\nActual: {actual}\nExpected: {expected}\n"
        )
    }
}
