use crate::cloudinit::iso_image::IsoImage;
use crate::cloudinit::{MetaDataFactory, UserDataFactory};
use crate::error::Result;
use crate::models::{Environment, Instance};
use crate::platform::System;
use crate::ssh::SshKeyGenerator;
use russh::keys::ssh_key::PrivateKey;

#[derive(Default)]
pub struct CloudInitImageFactory;

impl CloudInitImageFactory {
    pub fn create(
        &self,
        system: &dyn System,
        env: &Environment,
        instance: &Instance,
    ) -> Result<()> {
        let cloud_init_path = env.get_cloud_init_file(&instance.name);

        if system.exists_path(&cloud_init_path) {
            return Ok(());
        }

        let generator = SshKeyGenerator::new();
        let client_key_path = env.get_ssh_private_key_file(&instance.name);
        let client_key = system
            .exists_path(&client_key_path)
            .then(|| generator.read_key(system, &client_key_path))
            .and_then(|key| key.ok());

        // Instances created before host key generation have none
        let host_key_path = env.get_ssh_host_key_file(&instance.name);
        let host_key = if system.exists_path(&host_key_path) {
            Some(generator.read_key(system, &host_key_path)?)
        } else {
            None
        };

        // Generate Cloud Init files
        let meta_data = MetaDataFactory.create(&instance.name);
        let timezone = system.get_timezone_name().unwrap_or_default();
        let client_key = client_key.as_ref().map(PrivateKey::public_key);
        let host_key = host_key.as_ref();
        let user_data = UserDataFactory.create(instance, client_key, host_key, &timezone)?;

        // Generate ISO file
        let files = [
            ("meta-data", meta_data.as_bytes()),
            ("user-data", user_data.as_bytes()),
        ];
        let image = IsoImage::build("cidata", &files);
        system.write_file(&cloud_init_path, &image)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::UserName;
    use crate::platform::SystemMock;
    use crate::ssh::TestKeys;
    use russh::keys::ssh_key::LineEnding;
    use std::str::FromStr;

    fn build_env() -> Environment {
        Environment::new(
            UserName::from_str("cubic").unwrap(),
            "/data".into(),
            "/cache".into(),
        )
    }

    fn build_instance() -> Instance {
        Instance {
            name: "test".to_string(),
            ..Instance::default()
        }
    }

    #[test]
    fn test_create_embeds_the_keys_of_the_instance() {
        let env = build_env();
        let client_key = TestKeys::build_private_key(1);
        let host_key = TestKeys::build_private_key(2);
        let client_text = client_key.to_openssh(LineEnding::LF).unwrap();
        let host_text = host_key.to_openssh(LineEnding::LF).unwrap();
        let system = SystemMock::new()
            .add_file(env.get_ssh_private_key_file("test"), client_text.as_bytes())
            .add_file(env.get_ssh_host_key_file("test"), host_text.as_bytes());

        CloudInitImageFactory
            .create(&system, &env, &build_instance())
            .unwrap();

        let image = system
            .get_written_file(env.get_cloud_init_file("test"))
            .unwrap();
        let image = String::from_utf8_lossy(&image);
        let client_pubkey = client_key.public_key().to_openssh().unwrap();
        let host_pubkey = host_key.public_key().to_openssh().unwrap();
        assert!(image.contains(&format!("ssh_authorized_keys: [{client_pubkey}]")));
        assert!(image.contains(&format!("ed25519_public: {host_pubkey}\n")));
    }

    #[test]
    fn test_create_sets_the_host_timezone_or_utc() {
        let env = build_env();

        let system = SystemMock::new().set_host_timezone("Region/City");
        CloudInitImageFactory
            .create(&system, &env, &build_instance())
            .unwrap();
        let image = system
            .get_written_file(env.get_cloud_init_file("test"))
            .unwrap();
        assert!(String::from_utf8_lossy(&image).contains("timezone: Region/City\n"));

        let system = SystemMock::new();
        CloudInitImageFactory
            .create(&system, &env, &build_instance())
            .unwrap();
        let image = system
            .get_written_file(env.get_cloud_init_file("test"))
            .unwrap();
        assert!(String::from_utf8_lossy(&image).contains("timezone: UTC\n"));
    }

    #[test]
    fn test_create_keeps_an_existing_image() {
        let env = build_env();
        let system = SystemMock::new().add_file(env.get_cloud_init_file("test"), b"existing");

        CloudInitImageFactory
            .create(&system, &env, &build_instance())
            .unwrap();

        let written = system.get_written_file(env.get_cloud_init_file("test"));
        assert_eq!(written, Some(b"existing".to_vec()));
    }
}
