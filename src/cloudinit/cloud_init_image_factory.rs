use crate::cloudinit::iso_image::IsoImage;
use crate::cloudinit::{MetaDataFactory, UserDataFactory};
use crate::error::Result;
use crate::models::{Environment, Instance};
use crate::platform::System;
use crate::ssh::SshKeyGenerator;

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

        // Generate SSH public key
        let privatekey = env.get_ssh_private_key_file(&instance.name);
        let pubkey = system
            .exists_path(&privatekey)
            .then(|| SshKeyGenerator::new().generate_public_key(system, &privatekey))
            .and_then(|key| key.ok())
            .unwrap_or_default();

        // Instances created before host key generation have none
        let host_key_path = env.get_ssh_host_key_file(&instance.name);
        let host_key = if system.exists_path(&host_key_path) {
            let private_key = system.read_file_to_string(&host_key_path)?;
            let public_key = SshKeyGenerator::new().generate_public_key(system, &host_key_path)?;
            Some((private_key, public_key))
        } else {
            None
        };

        // Generate Cloud Init files
        let meta_data = MetaDataFactory.create(&instance.name);
        let timezone = system.get_timezone_name().unwrap_or_default();
        let user_data = UserDataFactory.create(instance, &pubkey, host_key.as_ref(), &timezone);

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
        let system = SystemMock::new();
        let env = build_env();
        let generator = SshKeyGenerator::new();
        let client_key = env.get_ssh_private_key_file("test");
        let host_key = env.get_ssh_host_key_file("test");
        generator.generate_key(&system, &client_key).unwrap();
        generator.generate_key(&system, &host_key).unwrap();

        CloudInitImageFactory
            .create(&system, &env, &build_instance())
            .unwrap();

        let image = system
            .get_written_file(env.get_cloud_init_file("test"))
            .unwrap();
        let image = String::from_utf8_lossy(&image);
        let client_pubkey = generator.generate_public_key(&system, &client_key).unwrap();
        let host_pubkey = generator.generate_public_key(&system, &host_key).unwrap();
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
