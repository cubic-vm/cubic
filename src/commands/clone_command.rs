use crate::actions::{ClaimInstanceNameAction, CreateInstanceAction, LoadInstanceAction};
use crate::commands::{Command, Context};
use crate::error::{Error, Result};
use crate::models::{InstanceName, LOW_DISK_SPACE_WARNING, ResourceAllocator};
use crate::util::ResourceLock;
use crate::view::Spinner;
use clap::Parser;
use std::sync::Arc;

/// Clone a VM instance
///
/// Examples:
///
///   Clone the VM instance 'my-instance' as 'my-instance2':
///   $ cubic clone my-instance my-instance2
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct CloneCommand {
    /// Name of the virtual machine instance to clone
    name: InstanceName,
    /// Name of the copy
    new_name: InstanceName,
}

impl Command for CloneCommand {
    async fn run(&self, context: &Context) -> Result<u8> {
        let console = context.get_console();

        if ResourceAllocator::is_disk_space_low(context.get_system(), context.get_env()) {
            console.warn(LOW_DISK_SPACE_WARNING);
        }

        let names = [self.name.as_str(), self.new_name.as_str()];
        let _locks = ResourceLock::acquire_instances(context, &names)?;

        // Load source instance info
        let source = &LoadInstanceAction::new().run(context, self.name.as_str())?;

        // Verify that the source instance is stopped
        if context.get_vm(source).is_running() {
            return Err(Error::InstanceNotStopped(source.name.to_string()));
        }

        // Verify that the target name is available
        ClaimInstanceNameAction::new().run(context, self.new_name.as_str())?;

        let text = format!("Cloning {} to {}", self.name, self.new_name);
        let _spinner = Spinner::new(Arc::clone(console), text);

        // Load source instance info
        let image_path = &context
            .get_env()
            .get_instance_image_file(self.name.as_str());

        // Setup target instance info
        let mut target = source.clone();
        target.name = self.new_name.to_string();
        target.ssh_port = context.get_system().bind_port()?;

        // Create VM instance
        // The copied image keeps the size of the source
        let mut action = CreateInstanceAction::new();
        action.run(context, image_path, target, None, false).await?;

        console.notice(&format!("Cloned {} to {}", self.name, self.new_name));
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::models::{Environment, Instance};
    use crate::platform::SystemMock;
    use crate::ssh::{SshKeyGenerator, TestKeys};
    use std::str::FromStr;

    #[tokio::test]
    async fn test_clone_rejects_existing_target_name() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![
            Instance {
                name: "test".to_string(),
                ..Instance::default()
            },
            Instance {
                name: "test2".to_string(),
                ..Instance::default()
            },
        ]);
        let context = builder.build();

        let result = CloneCommand {
            name: InstanceName::from_str("test").unwrap(),
            new_name: InstanceName::from_str("test2").unwrap(),
        }
        .run(&context)
        .await;

        assert!(matches!(
            result,
            Err(Error::InstanceAlreadyExists(ref name)) if name == "test2"
        ));
    }

    #[tokio::test]
    async fn test_clone_rejects_running_source() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ..Instance::default()
        }]);
        builder.set_running(&["test"]);
        let context = builder.build();

        let result = CloneCommand {
            name: InstanceName::from_str("test").unwrap(),
            new_name: InstanceName::from_str("newname").unwrap(),
        }
        .run(&context)
        .await;

        assert!(matches!(
            result,
            Err(Error::InstanceNotStopped(ref name)) if name == "test"
        ));
    }

    #[tokio::test]
    async fn test_clone_pins_a_new_host_key() {
        let env = Environment::default();
        let source_image = env.get_instance_image_file("test");
        let target_image = env.get_instance_image_file("test2.tmp");
        let resize = format!("qemu-img resize {} 0", target_image.display());
        let system = SystemMock::new()
            .add_file(source_image, b"qcow2 image")
            .add_command_output(&resize, b"");
        let builder = ContextBuilder::new(system);
        let system = Arc::clone(builder.get_system());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ssh_host_key: Some(TestKeys::build_public_key(1)),
            ..Instance::default()
        }]);
        let context = builder.build();

        CloneCommand {
            name: InstanceName::from_str("test").unwrap(),
            new_name: InstanceName::from_str("test2").unwrap(),
        }
        .run(&context)
        .await
        .unwrap();

        let clone = LoadInstanceAction::new().read(&context, "test2").unwrap();
        let host_key = SshKeyGenerator::new()
            .read_key(system.as_ref(), &env.get_ssh_host_key_file("test2"))
            .unwrap();
        assert_eq!(clone.ssh_host_key.as_ref(), Some(host_key.public_key()));
    }
}
