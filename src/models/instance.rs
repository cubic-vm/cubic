use crate::models::{Arch, DataSize, PortForward, UserName};
use russh::keys::ssh_key::PublicKey;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    #[serde(skip)]
    pub name: String,
    #[serde(default)]
    pub arch: Arch,
    #[serde(default)]
    pub user: UserName,
    /// Guest OS, seeded from the image the instance was created from
    #[serde(default)]
    pub os: Option<String>,
    pub cpus: u16,
    pub mem: DataSize,
    pub ssh_port: u16,
    #[serde(default)]
    pub hostfwd: Vec<PortForward>,
    #[serde(default)]
    pub execute: Option<String>,
    #[serde(default)]
    pub isolate: bool,
    /// Guest SSH host key, pinned when the instance is created
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "Instance::serialize_host_key",
        deserialize_with = "Instance::deserialize_host_key"
    )]
    pub ssh_host_key: Option<PublicKey>,
    /// Set by `cubic run --rm`, the instance is deleted once it stops
    #[serde(default)]
    pub auto_remove: bool,
    /// Waiting for the first boot, where cloud-init still creates the user
    #[serde(default)]
    pub first_boot: bool,
}

impl Instance {
    pub fn get_shell(&self) -> &str {
        if self.is_alpine() {
            "/bin/ash"
        } else {
            "/bin/bash"
        }
    }

    pub fn get_privilege_tool(&self) -> &str {
        if self.is_alpine() { "doas" } else { "sudo" }
    }

    fn is_alpine(&self) -> bool {
        self.os
            .as_deref()
            .is_some_and(|os| os.starts_with("alpine:"))
    }

    fn serialize_host_key<S: Serializer>(
        key: &Option<PublicKey>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let text = key.as_ref().map(|key| key.to_openssh()).transpose();
        text.map_err(ser::Error::custom)?.serialize(serializer)
    }

    fn deserialize_host_key<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<PublicKey>, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?;
        let key = text.map(|text| PublicKey::from_openssh(text.trim()));
        key.transpose().map_err(de::Error::custom)
    }
}
