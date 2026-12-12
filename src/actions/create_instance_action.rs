use crate::actions::ModifyInstanceAction;
use crate::commands::Context;
use crate::error::Result;
use crate::models::{DataSize, Instance};
use crate::qemu::QemuImg;
use crate::ssh::SshKeyGenerator;
use std::path::Path;

#[derive(Default)]
pub struct CreateInstanceAction;

impl CreateInstanceAction {
    pub fn new() -> Self {
        Self
    }

    pub async fn run(
        &mut self,
        context: &Context,
        image_path: &Path,
        instance: Instance,
        disk: Option<&DataSize>,
        auto_remove: bool,
    ) -> Result<()> {
        let system = context.get_system();
        let env = context.get_env();
        let tmp_name = format!("{}.tmp", instance.name);
        let target_dir = &env.get_instance_dir2(&instance.name);
        let tmp_dir = &env.get_instance_dir2(&tmp_name);

        let mut target = instance.clone();
        let result = self
            .build_staging_dir(context, &tmp_name, image_path, instance, disk, auto_remove)
            .await
            .and_then(|()| system.rename_file(tmp_dir, target_dir))
            .and_then(|()| ModifyInstanceAction::new().run(context, &mut target, |_| {}));

        // Free the space of a partial image, the error that broke the create wins
        if result.is_err() {
            system.remove_dir(tmp_dir).ok();
        }
        result
    }

    async fn build_staging_dir(
        &self,
        context: &Context,
        tmp_name: &str,
        image_path: &Path,
        instance: Instance,
        disk: Option<&DataSize>,
        auto_remove: bool,
    ) -> Result<()> {
        let system = context.get_system();
        let env = context.get_env();
        let tmp_image = &env.get_instance_image_file(tmp_name);
        let qemu_img = QemuImg::new(system);

        // Create directory
        let tmp_dir = &env.get_instance_dir2(tmp_name);
        system.remove_dir(tmp_dir).ok();
        system.create_dir(tmp_dir)?;

        // Create SSH keys, the host key is pinned before the guest ever boots
        let generator = SshKeyGenerator::new();
        generator.generate_key(system, &env.get_ssh_private_key_file(tmp_name))?;
        let host_key = generator.generate_key(system, &env.get_ssh_host_key_file(tmp_name))?;

        // Create virtual machine instance image file
        if auto_remove {
            qemu_img.create_overlay(image_path, tmp_image).await?;
        } else {
            system.copy_file(image_path, tmp_image)?;
        }

        if let Some(disk) = disk {
            qemu_img.resize(tmp_image, disk.get_bytes() as u64).await?;
        }

        // Write configuration file
        let mut instance = Instance {
            name: tmp_name.to_string(),
            ..instance
        };
        ModifyInstanceAction::new().run(context, &mut instance, |instance| {
            instance.auto_remove = auto_remove;
            instance.first_boot = true;
            instance.ssh_host_key = Some(host_key.public_key().clone());
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::LoadInstanceAction;
    use crate::commands::ContextBuilder;
    use crate::models::Environment;
    use crate::platform::{FileSystem, SystemMock};
    use std::sync::Arc;

    #[tokio::test]
    async fn test_run_removes_the_staging_dir_when_a_step_fails() {
        let builder = ContextBuilder::new(SystemMock::new());
        let system = Arc::clone(builder.get_system());
        let context = builder.build();
        let instance = Instance {
            name: "test".to_string(),
            ..Instance::default()
        };

        // The image is missing, so copying it fails after the dir and key exist
        let image = Path::new("/missing.img");
        let mut action = CreateInstanceAction::new();
        let result = action.run(&context, image, instance, None, false).await;

        assert!(result.is_err());
        let tmp_dir = Environment::default().get_instance_dir2("test.tmp");
        assert!(!system.exists_path(&tmp_dir));
    }

    #[tokio::test]
    async fn test_run_replaces_a_leftover_staging_dir() {
        let env = Environment::default();
        let leftover = env.get_instance_toml_config_file("test.tmp");
        let system = SystemMock::new()
            .add_dir(env.get_instance_dir2("test.tmp"))
            .add_file(leftover, b"cpus = 9\nmem = 1024\nssh_port = 2222\n")
            .add_file("/image.img", b"");
        let context = ContextBuilder::new(system).build();
        let instance = Instance {
            name: "test".to_string(),
            cpus: 2,
            ..Instance::default()
        };

        let mut action = CreateInstanceAction::new();
        let image = Path::new("/image.img");
        let result = action.run(&context, image, instance, None, false).await;
        result.unwrap();

        let created = LoadInstanceAction::new().read(&context, "test").unwrap();
        assert_eq!(created.cpus, 2);
    }
}
